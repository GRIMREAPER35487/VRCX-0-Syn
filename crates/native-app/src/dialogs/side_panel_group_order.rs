//! `SidePanelFavoriteGroupOrderDialog`
//! (`src/components/sidebar/side-panel/SidePanelFavoriteGroupOrderDialog.tsx`):
//! the side panel's "Edit Group Order" dialog. A draft list of the chosen
//! favourite groups, each row with move up / move down; Reset clears the
//! stored order, Confirm stores the draft (`useSidePanelSettingsState`'s
//! `resetFavoriteGroupOrder` / `confirmFavoriteGroupOrder`).
//!
//! It opens on the app's dialog stack ([`super::host`]) as a popover dialog.

use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, Window};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, radius_xl, text, theme};

const DIALOG_ID: &str = "side-panel-group-order";
const DIALOG_WIDTH: f32 = 384.;

/// A favourite group: its key and label (`FavoriteGroupItem`).
pub type Group = (String, String);

/// Runs with the final key order when Confirm is pressed.
pub type OnConfirm = Rc<dyn Fn(Vec<String>, &mut App)>;
/// Runs when Reset is pressed (the stored order is cleared).
pub type OnReset = Rc<dyn Fn(&mut App)>;

struct GroupOrderDialog {
    draft: Vec<Group>,
    /// `orderedFavoriteGroupItems` once the stored order is cleared.
    defaults: Vec<Group>,
}

impl GroupOrderDialog {
    /// `moveArrayItem`.
    fn move_item(&mut self, index: usize, delta: isize, cx: &mut Context<Self>) {
        let Some(target) = index.checked_add_signed(delta) else {
            return;
        };
        if target >= self.draft.len() || index >= self.draft.len() {
            return;
        }
        let item = self.draft.remove(index);
        self.draft.insert(target, item);
        cx.notify();
    }
}

impl Render for GroupOrderDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let last = self.draft.len().saturating_sub(1);
        let (smooth_scroll, smooth_glide) =
            vrcx_0_native_kit::smooth_scroll::smooth_parts("side-panel-group-order", window, cx);
        let rows = self.draft.iter().enumerate().map(|(index, (key, label))| {
            let (up, down) = (this.clone(), this.clone());
            let name = vec![("item", label.clone())];
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(6.))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .text_size(px(text::SM))
                .child(div().flex_1().min_w(px(0.)).truncate().child(label.clone()))
                .child(
                    Button::new(
                        gpui::SharedString::from(format!("group-order-up-{key}")),
                        "",
                    )
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("arrow-up")
                    .title(t_with("accessibility.move_item_up", &name, cx))
                    .disabled(index == 0)
                    .on_click(move |_, _, cx| up.update(cx, |d, cx| d.move_item(index, -1, cx))),
                )
                .child(
                    Button::new(
                        gpui::SharedString::from(format!("group-order-down-{key}")),
                        "",
                    )
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("arrow-down")
                    .title(t_with("accessibility.move_item_down", &name, cx))
                    .disabled(index == last)
                    .on_click(move |_, _, cx| down.update(cx, |d, cx| d.move_item(index, 1, cx))),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(text::BASE))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(t("side_panel.settings.edit_group_order", cx)),
            )
            .child(
                div()
                    .id("group-order-list")
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .track_scroll(&smooth_scroll)
                    .child(smooth_glide)
                    .py(px(8.))
                    .children(rows),
            )
    }
}

/// `DialogFooter`: Reset (secondary) and Confirm.
fn footer(
    state: &Entity<GroupOrderDialog>,
    on_confirm: &OnConfirm,
    on_reset: &OnReset,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let (reset_state, confirm_state) = (state.clone(), state.clone());
    let (on_confirm, on_reset) = (on_confirm.clone(), on_reset.clone());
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
            Button::new("group-order-reset", t("common.actions.reset", cx))
                .variant(ButtonVariant::Secondary)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| {
                    on_reset(cx);
                    reset_state.update(cx, |d, cx| {
                        d.draft = d.defaults.clone();
                        cx.notify();
                    });
                }),
        )
        .child(
            Button::new("group-order-confirm", t("common.actions.confirm", cx))
                .size(ButtonSize::Sm)
                .on_click(move |_, window, cx| {
                    let keys = confirm_state
                        .read(cx)
                        .draft
                        .iter()
                        .map(|(key, _)| key.clone())
                        .collect();
                    on_confirm(keys, cx);
                    super::host::close(DIALOG_ID, window, cx);
                }),
        )
        .into_any_element()
}

/// Opens the dialog on `items` (`orderedFavoriteGroupItems`); `defaults` is
/// what the list shows after Reset.
pub fn open(
    items: Vec<Group>,
    defaults: Vec<Group>,
    on_confirm: OnConfirm,
    on_reset: OnReset,
    window: &mut Window,
    cx: &mut App,
) {
    let state = cx.new(|_| GroupOrderDialog {
        draft: items,
        defaults,
    });
    let footer_state = state.clone();
    super::host::open(
        DIALOG_ID,
        state,
        super::host::DialogSpec::popover(|viewport| {
            DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)
        })
        .footer(move |_, cx| footer(&footer_state, &on_confirm, &on_reset, cx)),
        window,
        cx,
    );
}
