//! `EntityPanel.tsx`: the people and worlds the answers surfaced, as cards
//! (a user opens through its list row and hover card, a world as a button).

use gpui::{div, prelude::*, AnyElement, Context, SharedString, Window};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::AssistantDialog;
use crate::entity::actions::{open_user, open_world, WorldTarget};
use crate::entity::user::UserListItem;

impl AssistantDialog {
    pub(super) fn entity_panel(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let entities = self
            .store
            .active
            .as_ref()
            .and_then(|id| self.store.surfaced.get(id))
            .cloned()
            .unwrap_or_default();
        let session = self.session.clone();
        let cards = entities.iter().map(|entity| {
            let card = div()
                .w_full()
                .max_w(px(288.))
                .overflow_hidden()
                .rounded(radius_lg())
                .border_1()
                .border_color(p.alpha("border", 40.))
                .bg(p.alpha("card", 40.));
            if entity.kind == "world" {
                let id = entity.id.clone();
                card.child(
                    div()
                        .id(SharedString::from(format!("entity-world-{}", entity.id)))
                        .flex()
                        .w_full()
                        .items_center()
                        .gap(px(8.))
                        .p(px(12.))
                        .cursor_pointer()
                        .text_size(px(text::SM))
                        .hover(|s| s.bg(p.get("state-hover-surface")))
                        .on_click(move |_, window, cx| {
                            open_world(
                                WorldTarget {
                                    target: id.clone(),
                                    ..Default::default()
                                },
                                window,
                                cx,
                            );
                        })
                        .child(icon("globe", 16., muted))
                        .child(div().truncate().child(if entity.display_name.is_empty() {
                            entity.id.clone()
                        } else {
                            entity.display_name.clone()
                        })),
                )
                .into_any_element()
            } else {
                let friend = session.read(cx).roster.friends.get(&entity.id);
                let image = friend.map(|f| f.icon_url.clone()).unwrap_or_default();
                let name = friend
                    .map(|f| f.display_name.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| {
                        if entity.display_name.is_empty() {
                            entity.id.clone()
                        } else {
                            entity.display_name.clone()
                        }
                    });
                let id = entity.id.clone();
                let title = name.clone();
                card.child(
                    UserListItem::new(format!("entity-user-{}", entity.id), name)
                        .image(image)
                        .user_id(entity.id.clone())
                        .on_open(move |_, window, cx| {
                            open_user((id.clone(), title.clone()), window, cx)
                        }),
                )
                .into_any_element()
            }
        });
        let empty = entities.is_empty().then(|| {
            div()
                .px(px(8.))
                .py(px(24.))
                .text_center()
                .text_size(px(text::XS))
                .text_color(muted)
                .child(t("assistant.entities_empty", cx))
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .px(px(12.))
                    .py(px(8.))
                    .text_size(px(text::XS))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(t("assistant.entities_title", cx).to_uppercase()),
            )
            .child(
                ScrollArea::new("assistant-entities")
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .p(px(8.))
                            .pt_0()
                            .children(empty)
                            .children(cards),
                    ),
            )
            .into_any_element()
    }
}
