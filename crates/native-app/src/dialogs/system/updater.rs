//! `UpdaterDialog.tsx`, the update-check-disabled variant. The native app is
//! an update-check-disabled build (`app_update_check_disabled`, the no-op
//! updater port), so the dialog only says so: the channel switcher, release
//! check, download progress and install of the full variant need an update
//! loop this build does not have.

use gpui::{div, prelude::*, App, FontWeight, Window};
use vrcx_0_native_kit::components::{Badge, BadgeVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use crate::dialogs::host;

const DIALOG: &str = "updater";

/// `sm:max-w-sm`.
fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    384f32.min(f32::from(viewport.width) - 32.)
}

struct UpdaterDialog;

/// Opens the dialog (`setSystemHostOpen('updaterOpen', true)`).
pub fn open(window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|_| UpdaterDialog);
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(dialog_width),
        window,
        cx,
    );
}

impl Render for UpdaterDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let t_ = theme(cx);
        let p = t_.palette().clone();
        let dark = t_.is_dark();
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .line_height(px(16.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("dialog.system.label.vrcx_0_update", cx)),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(p.get("muted-foreground"))
                            .child(t(
                                "view.settings.general.application.update_check_disabled_build_description",
                                cx,
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("input"))
                    .bg(if dark {
                        p.alpha("input", 30.)
                    } else {
                        p.get("background")
                    })
                    .px(px(12.))
                    .py(px(8.))
                    .text_size(px(text::SM))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.get("foreground"))
                            .child(t(
                                "view.settings.general.application.check_for_updates_and_update",
                                cx,
                            )),
                    )
                    .child(
                        Badge::new(t(
                            "view.settings.general.application.update_check_disabled",
                            cx,
                        ))
                        .variant(BadgeVariant::Secondary),
                    ),
            )
    }
}
