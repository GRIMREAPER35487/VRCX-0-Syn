//! `FeedFirstRunTip`: a welcome alert on the Feed page of a user whose feed
//! is empty and who has not dismissed it (`onboarding_welcome_seen`), with
//! shortcuts to the VRCX and game log imports in the settings.

use gpui::{div, prelude::*, AnyElement, App, FontWeight, WeakEntity};
use vrcx_0_contracts::feed::FeedLatestQueryInput;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::FeedPage;
use crate::backend::Backend;

/// `WELCOME_SEEN_CONFIG_KEY`.
pub(super) const WELCOME_SEEN_KEY: &str = "onboarding_welcome_seen";

/// `useFirstRunTipVisibility`' check: the tip was not dismissed before and
/// the user's feed (no filters) has no row. `false` on any error.
pub(super) async fn needs_tip(backend: Backend, user_id: String) -> bool {
    backend
        .call(move |h| {
            if h.config_bool(WELCOME_SEEN_KEY, false) {
                return false;
            }
            let input = FeedLatestQueryInput {
                user_id,
                filters: Vec::new(),
                favorite_user_ids: Vec::new(),
                scoped_user_ids: Vec::new(),
                excluded_user_ids: Vec::new(),
                location_hidden_user_ids: Vec::new(),
                favorites_only: false,
                max_rows: 1,
            };
            h.local_data()
                .query_feed_latest(input)
                .map(|out| out.rows.is_empty())
                .unwrap_or(false)
        })
        .await
        .unwrap_or(false)
}

/// `gameLogImportSupported`: the host reads the game log.
fn game_log_import_supported() -> bool {
    vrcx_0_host_desktop::host_capabilities::current_host_capabilities()
        .runtime_game_log_ingest
        .supported
}

/// `navigate(getSettingDeepLinkPath(setting))`.
fn open_setting(setting: &'static str, window: &mut gpui::Window, cx: &mut App) {
    crate::route_params::navigate_with(
        "settings",
        &[("tab", "advanced"), ("setting", setting)],
        window,
        cx,
    );
}

/// The alert (`Alert` with `mb-3`): title, description, the import buttons
/// and the dismiss button in the corner (`AlertAction`, `top-2 right-2`,
/// with the alert's `pr-18`).
pub(super) fn view(page: WeakEntity<FeedPage>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let supported = game_log_import_supported();
    let outline = |id: &'static str, label: &'static str| {
        Button::new(id, t(label, cx))
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
    };
    let mut buttons = div().flex().flex_wrap().gap(px(8.)).mt(px(8.)).child(
        outline(
            "feed-tip-import-vrcx",
            "view.settings.advanced.advanced_ui.import_recovery.import_from_vrcx",
        )
        .on_click(|_, window, cx| {
            open_setting("advanced.import-recovery.import-from-vrcx", window, cx)
        }),
    );
    if supported {
        buttons = buttons.child(
            outline(
                "feed-tip-import-game-log",
                "view.settings.advanced.advanced_ui.import_recovery.game_log.label",
            )
            .on_click(|_, window, cx| {
                open_setting("advanced.import-recovery.gamelog-import", window, cx)
            }),
        );
    }
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .mb(px(12.))
        .gap(px(2.))
        .pl(px(10.))
        .pr(px(72.))
        .py(px(8.))
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("card"))
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
        .text_color(p.get("card-foreground"))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(t("view.feed.first_run_tip.title", cx)),
        )
        .child(div().text_color(p.get("muted-foreground")).child(t(
            if supported {
                "view.feed.first_run_tip.description"
            } else {
                "view.feed.first_run_tip.description_without_logs"
            },
            cx,
        )))
        .child(buttons)
        .child(
            div().absolute().top(px(8.)).right(px(8.)).child(
                Button::new("feed-tip-dismiss", t("view.feed.first_run_tip.dismiss", cx))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| {
                        let _ = page.update(cx, |page, cx| page.dismiss_tip(cx));
                    }),
            ),
        )
        .into_any_element()
}
