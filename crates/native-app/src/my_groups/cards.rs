//! `MyGroupCard`, `MyGroupMembershipCard`, `MyGroupsSelectionBar` and the
//! grids and sections of `MyGroupsPage.tsx`.

use gpui::{div, prelude::*, AnyElement, Context, FontWeight, SharedString, WeakEntity};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuItem, Tooltip};
use vrcx_0_native_kit::panels::CollapsibleSection;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::sortable::SortableItem;
use vrcx_0_native_kit::theme::{radius_md, text, text_features, theme};
use vrcx_0_native_kit::tile::TileShell;

use super::batch::Target;
use super::membership::{Action, Kind, MembershipRow};
use super::rows::{GroupRow, SectionKey, Visibility};
use super::MyGroupsPage;
use crate::entity::user::image_url;

/// The group icon, `EntityAvatar kind="group"`.
fn group_avatar(url: &str, size: f32, radius: f32, cx: &gpui::App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let fallback = move || {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(icon("users-round", size * 0.45, muted))
    };
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(radius))
        .overflow_hidden()
        .bg(p.get("muted"))
        .child(if url.is_empty() {
            fallback().into_any_element()
        } else {
            RemoteImage::new(url.to_string())
                .size_hint(size)
                .rounded(radius)
                .fallback(fallback())
                .into_any_element()
        })
        .into_any_element()
}

/// The `code · members` line of a card.
fn meta_line(group: &GroupRow) -> String {
    let code = group.code();
    match (code.is_empty(), group.member_count) {
        (true, None) => String::new(),
        (true, Some(count)) => count.to_string(),
        (false, None) => code,
        (false, Some(count)) => format!("{code} · {count}"),
    }
}

impl MyGroupsPage {
    fn open_group_dialog(group: &GroupRow, window: &mut gpui::Window, cx: &mut gpui::App) {
        // `openGroupDialog({ groupId, title, seedData: group })`: the card's
        // own record shows while the remote one loads.
        let seed = serde_json::json!({
            "id": group.id,
            "groupId": group.id,
            "name": group.name,
            "shortCode": group.short_code,
            "discriminator": group.discriminator,
            "memberCount": group.member_count,
            "iconUrl": group.icon_url,
            "bannerUrl": group.banner_url,
            "ownerId": group.owner_id,
        });
        crate::dialogs::group::open_seeded(
            (group.id.clone(), group.name.clone()),
            Some(seed),
            window,
            cx,
        );
    }

    /// `MyGroupCard`.
    pub(super) fn group_card(
        &self,
        group: &GroupRow,
        cell: f32,
        order_index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let endpoint = self.session.read(cx).endpoint.clone();
        let icon_url = image_url(&group.icon_url, 128, &endpoint);
        let banner_url = image_url(&group.banner_url, 512, &endpoint);
        let is_owner = super::rows::is_own_group(group, &self.loaded_for);
        let selected = self.selected.contains(&group.id);
        let order_editable = self.order_editable();
        let drag_disabled = !order_editable || self.order_saving;
        let edit_mode = self.edit_mode;
        let id = group.id.clone();
        let page = cx.weak_entity();
        let card_group = SharedString::from(format!("my-group-card-{id}"));

        let banner = div()
            .relative()
            .w_full()
            .h(px((cell / 3.).max(1.)))
            .flex_none()
            .overflow_hidden()
            .bg(p.get("muted"))
            .when(!banner_url.is_empty(), |el| {
                el.child(RemoteImage::new(banner_url.clone()).size_hint(512.))
            })
            .when(order_editable, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(4.))
                        .right(px(4.))
                        .rounded(px(4.))
                        .px(px(6.))
                        .bg(p.get("background"))
                        .text_size(px(text::XS))
                        .font_weight(FontWeight::MEDIUM)
                        .font_features(text_features(&["tnum"]))
                        .child((order_index + 1).to_string()),
                )
            });

        let flags = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .when(is_owner, |el| {
                el.child(Tooltip::new(
                    format!("my-group-owner-{id}"),
                    icon("crown", 14., gpui::hsla(0.12, 0.96, 0.56, 1.)),
                    t("dialog.group.label.owner_2", cx),
                ))
            })
            .when(group.visibility != Visibility::Visible, |el| {
                let (name, key) = if group.visibility == Visibility::Friends {
                    ("users", Visibility::Friends.label_key())
                } else {
                    ("eye-off", Visibility::Hidden.label_key())
                };
                el.child(Tooltip::new(
                    format!("my-group-visibility-{id}"),
                    icon(name, 14., muted),
                    t(key, cx),
                ))
            });

        let meta = meta_line(group);
        let body = div()
            .flex()
            .h(px(56.))
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(8.))
            .child(
                div()
                    .relative()
                    .top(px(-16.))
                    .flex_none()
                    .child(group_avatar(&icon_url, 48., 12., cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .font_weight(FontWeight::MEDIUM)
                            .child(SharedString::from(group.label().to_string())),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .font_features(text_features(&["tnum"]))
                            .child(SharedString::from(meta)),
                    ),
            )
            .child(flags);

        let (open_page, open_group, open_id) = (page.clone(), group.clone(), id.clone());
        let tile = TileShell::new(format!("my-group-tile-{id}"), selected, cx)
            .flex()
            .flex_col()
            .size_full()
            .when(!drag_disabled, |el| el.cursor_grab())
            .on_activate(move |window, cx| {
                if edit_mode {
                    let id = open_id.clone();
                    let _ = open_page.update(cx, |page, cx| page.toggle_selected(&id, cx));
                } else {
                    Self::open_group_dialog(&open_group, window, cx);
                }
            })
            .child(banner)
            .child(body);

        let mut card = div()
            .group(card_group.clone())
            .relative()
            .min_w_0()
            .size_full()
            .child(tile);

        if edit_mode {
            let toggle_page = page.clone();
            let toggle_id = id.clone();
            card = card.child(div().absolute().top(px(8.)).left(px(8.)).child(
                Checkbox::new(format!("my-group-check-{id}"), selected).on_change(
                    move |checked, _, cx| {
                        let id = toggle_id.clone();
                        let _ = toggle_page.update(cx, |page, cx| {
                            if page.selected.contains(&id) != checked {
                                page.toggle_selected(&id, cx);
                            }
                        });
                    },
                ),
            ));
        } else {
            card = card.child(
                div()
                    .absolute()
                    .top(px(4.))
                    .right(px(4.))
                    .when(self.batch.busy, |el| el.invisible())
                    .opacity(0.)
                    .group_hover(card_group, |s| s.opacity(1.))
                    .child(self.card_menu(group, is_owner, page, cx)),
            );
        }

        let item = div().min_w_0().size_full().child(card);
        if edit_mode && order_editable {
            SortableItem::new(&self.sortable, id, item)
                .whole()
                .disabled(drag_disabled)
                .into_any_element()
        } else {
            item.into_any_element()
        }
    }

    /// The card's actions menu: visibility options and Leave.
    fn card_menu(
        &self,
        group: &GroupRow,
        is_owner: bool,
        page: WeakEntity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = &group.id;
        let mut menu = DropdownMenu::new(
            format!("my-group-menu-{id}"),
            Button::new(format!("my-group-more-{id}"), "")
                .variant(ButtonVariant::Secondary)
                .size(ButtonSize::IconXs)
                .icon("more-horizontal")
                .disabled(self.batch.busy)
                .title(t("view.my_groups.row_actions", cx)),
        )
        .width(192.)
        .align(Align::End);
        for option in Visibility::ALL {
            let (page, target) = (page.clone(), self.target_of(group));
            menu = menu.entry(
                MenuItem::new(t(option.label_key(), cx))
                    .disabled(option == group.visibility)
                    .on_select(move |_, cx| {
                        let target = target.clone();
                        let _ = page
                            .update(cx, |page, cx| page.set_visibility(vec![target], option, cx));
                    }),
            );
        }
        if !is_owner {
            let target = self.target_of(group);
            menu = menu.separator().entry(
                MenuItem::new(t("view.my_groups.leave", cx))
                    .icon("log-out")
                    .destructive()
                    .on_select(move |window, cx| {
                        let target = target.clone();
                        let _ =
                            page.update(cx, |page, cx| page.leave_groups(vec![target], window, cx));
                    }),
            );
        }
        menu.into_any_element()
    }

    pub(super) fn target_of(&self, group: &GroupRow) -> Target {
        Target {
            group_id: group.id.clone(),
            name: group.name.clone(),
        }
    }

    /// `MyGroupMembershipCard`.
    pub(super) fn membership_card(
        &self,
        row: &MembershipRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let group = &row.group;
        let endpoint = self.session.read(cx).endpoint.clone();
        let icon_url = image_url(&group.icon_url, 128, &endpoint);
        let key = format!("{:?}-{}", row.kind, group.id);
        let disabled = !self.membership.busy_group.is_empty();
        let page = cx.weak_entity();

        let mut buttons = div().flex().flex_wrap().justify_end().gap(px(6.));
        let specs: Vec<(String, Action, ButtonVariant)> = match row.kind {
            Kind::Invited => vec![
                (
                    t("view.my_groups.accept_invite", cx).to_string(),
                    Action::Accept,
                    ButtonVariant::Default,
                ),
                (
                    t("view.my_groups.decline_invite", cx).to_string(),
                    Action::Decline,
                    ButtonVariant::Outline,
                ),
                (
                    t("view.my_groups.block", cx).to_string(),
                    Action::Block,
                    ButtonVariant::Ghost,
                ),
            ],
            Kind::Requested => vec![(
                t("view.my_groups.cancel_request", cx).to_string(),
                Action::Cancel,
                ButtonVariant::Outline,
            )],
            Kind::Blocked => vec![(
                t("view.my_groups.unblock", cx).to_string(),
                Action::Unblock,
                ButtonVariant::Outline,
            )],
        };
        for (label, action, variant) in specs {
            let (page, row) = (page.clone(), row.clone());
            buttons = buttons.child(
                Button::new(format!("my-group-membership-{key}-{action:?}"), label)
                    .variant(variant)
                    .size(ButtonSize::Xs)
                    .disabled(disabled)
                    .on_click(move |_, window, cx| {
                        let row = row.clone();
                        let _ = page.update(cx, |page, cx| {
                            page.membership_action(row, action, window, cx)
                        });
                    }),
            );
        }

        let open_group = group.clone();
        let header = div()
            .id(SharedString::from(format!(
                "my-group-membership-open-{key}"
            )))
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .on_click(move |_, window, cx| Self::open_group_dialog(&open_group, window, cx))
            .child(group_avatar(&icon_url, 40., 8., cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .font_weight(FontWeight::MEDIUM)
                            .child(SharedString::from(group.label().to_string())),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .font_features(text_features(&["tnum"]))
                            .child(SharedString::from(meta_line(group))),
                    ),
            );
        TileShell::new(format!("my-group-membership-tile-{key}"), false, cx)
            .inert(false)
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(10.))
            .child(header)
            .child(buttons)
            .into_any_element()
    }

    /// `MyGroupsSelectionBar`.
    pub(super) fn selection_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let selected: Vec<GroupRow> = self
            .visible_groups()
            .into_iter()
            .filter(|g| self.selected.contains(&g.id))
            .collect();
        let leavable: Vec<GroupRow> = selected
            .iter()
            .filter(|g| !super::rows::is_own_group(g, &self.loaded_for))
            .cloned()
            .collect();
        let busy = self.batch.busy;
        let status = match (busy, self.batch.progress) {
            (true, Some((current, total))) => t_with(
                "view.my_groups.batch_progress",
                &[
                    ("current", current.to_string()),
                    ("total", total.to_string()),
                ],
                cx,
            ),
            _ => t_with(
                "view.my_groups.selected_count",
                &[("count", selected.len().to_string())],
                cx,
            ),
        };
        let all_selected = self.all_selected();
        let page = cx.weak_entity();

        let select_page = page.clone();
        let select_all = Button::new(
            "my-groups-select-all",
            if all_selected {
                t("view.tools.gallery_selection.deselect_all", cx)
            } else {
                t("view.tools.gallery_selection.select_all", cx)
            },
        )
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::Sm)
        .disabled(busy)
        .on_click(move |_, _, cx| {
            let _ = select_page.update(cx, |page, cx| page.toggle_select_all(cx));
        });

        let selected_targets: Vec<Target> = selected.iter().map(|g| self.target_of(g)).collect();
        let mut visibility_menu = DropdownMenu::new(
            "my-groups-bar-visibility",
            Button::new(
                "my-groups-bar-visibility-button",
                t("dialog.group.actions.visibility", cx),
            )
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .icon("eye")
            .disabled(busy || selected.is_empty()),
        )
        .align(Align::Center);
        for option in Visibility::ALL {
            let (page, targets) = (page.clone(), selected_targets.clone());
            visibility_menu = visibility_menu.entry(
                MenuItem::new(t(option.label_key(), cx)).on_select(move |_, cx| {
                    let targets = targets.clone();
                    let _ = page.update(cx, |page, cx| page.set_visibility(targets, option, cx));
                }),
            );
        }

        let leave_label = if leavable.len() < selected.len() {
            t_with(
                "view.my_groups.leave_partial",
                &[("count", leavable.len().to_string())],
                cx,
            )
        } else {
            t("view.my_groups.leave", cx)
        };
        let leave_targets: Vec<Target> = leavable.iter().map(|g| self.target_of(g)).collect();
        let leave_page = page.clone();
        let leave_button = Button::new("my-groups-bar-leave", leave_label)
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .icon("log-out")
            .disabled(busy || leavable.is_empty())
            .on_click(move |_, window, cx| {
                let targets = leave_targets.clone();
                let _ = leave_page.update(cx, |page, cx| page.leave_groups(targets, window, cx));
            });
        let leave: AnyElement = if leavable.is_empty() {
            Tooltip::new(
                "my-groups-bar-leave-locked",
                leave_button,
                t("view.my_groups.leave_owner_locked", cx),
            )
            .into_any_element()
        } else {
            leave_button.into_any_element()
        };

        let clear_page = page;
        let clear = Button::new("my-groups-bar-clear", t("common.actions.clear", cx))
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .disabled(busy || selected.is_empty())
            .on_click(move |_, _, cx| {
                let _ = clear_page.update(cx, |page, cx| {
                    page.selected.clear();
                    cx.notify();
                });
            });

        div()
            .absolute()
            .bottom(px(16.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.get("popover"))
                    .p(px(6.))
                    .shadow_md()
                    .child(
                        div()
                            .px(px(8.))
                            .text_size(px(text::SM))
                            .font_features(text_features(&["tnum"]))
                            .child(status),
                    )
                    .child(select_all)
                    .child(visibility_menu)
                    .child(leave)
                    .child(clear),
            )
            .into_any_element()
    }

    /// A grid of `minmax(14rem, 1fr)` cells.
    pub(super) fn grid(&self, cells: Vec<AnyElement>, cols: usize) -> gpui::Div {
        div()
            .grid()
            .grid_cols(cols.max(1) as u16)
            .gap(px(8.))
            .w_full()
            .children(cells.into_iter().map(|cell| div().min_w_0().child(cell)))
    }

    /// `ListSectionHeader` and the section's grid.
    pub(super) fn section(
        &self,
        key: SectionKey,
        count: usize,
        content: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.open_sections[key.index()];
        let page = cx.weak_entity();
        let mut section = CollapsibleSection::new(
            format!("my-groups-section-{}", key.index()),
            t(key.title_key(), cx),
            open,
        )
        .count(count)
        .on_toggle(move |_, _, cx| {
            let _ = page.update(cx, |page, cx| page.toggle_section(key, cx));
        });
        if let Some(content) = content.filter(|_| open) {
            section = section.content(div().pt(px(4.)).child(content));
        }
        section.into_any_element()
    }
}
