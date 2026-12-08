//! `IntegrationApiInformationTypesDialog` (`IntegrationApiSettingsGroup.tsx`):
//! what the Integration API shares. The room information is always on.

use gpui::{div, prelude::*, App, Context, Entity, FontWeight, Window};
use vrcx_0_native_kit::components::{icon, Badge, BadgeVariant, Checkbox};
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::host;
use super::settings_integration_ui::{header, width_lg};
use crate::session::Session;

const DIALOG: &str = "settings-integration-info";

struct InfoDialog;

pub fn open(_session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|_| InfoDialog);
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(width_lg),
        window,
        cx,
    );
}

impl Render for InfoDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t(
                    "view.settings.integrations.integration_api.information_types",
                    cx,
                ),
                t(
                    "view.settings.integrations.integration_api.information_types_description",
                    cx,
                ),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .p(px(12.))
                    .rounded(radius_lg())
                    .border_1()
                    .border_color(p.alpha("primary", 20.))
                    .bg(p.alpha("primary", 4.))
                    .child(div().mt(px(2.)).child(Checkbox::new("integration-info-room", true)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(icon("users-round", 16., p.get("primary")))
                                    .child(
                                        div()
                                            .text_size(px(text::SM))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(t(
                                                "view.settings.integrations.integration_api.room_information",
                                                cx,
                                            )),
                                    )
                                    .child(
                                        Badge::new(t(
                                            "view.settings.integrations.integration_api.information_type_fixed",
                                            cx,
                                        ))
                                        .variant(BadgeVariant::Secondary),
                                    ),
                            )
                            .child(field_description(
                                t(
                                    "view.settings.integrations.integration_api.room_information_description",
                                    cx,
                                ),
                                cx,
                            )),
                    ),
            )
    }
}
