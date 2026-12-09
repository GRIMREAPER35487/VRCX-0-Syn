//! The VR tab (`SettingsVrTab.tsx` and `useSettingsVrTabState.ts`): the VR
//! notification, HMD notification, wrist overlay and test mode cards.
//!
//! Every setting is stored through [`Prefs`] in the TSX's config keys and
//! formats (timeouts in milliseconds, opacity 0..=100). The wrist overlay
//! switch goes through the host (`appVrOverlayEnabledSet`) as the TSX does,
//! and the test-mode switch through `appVrOverlayTestModeSet`. The three
//! "Configure" buttons open the activity-filter dialogs. The remaining
//! settings are persisted only: the native app has no VR overlay consumer
//! of its own (the overlay runtime reads the config rows).

use gpui::{
    div, prelude::*, AnyElement, AnyView, App, Context, Entity, SharedString, Subscription, Window,
};
use gpui_component::input::InputState;
use vrcx_0_native_kit::forms::{NumberField, Slider};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::fields::{
    self, button_row, card, select_row, switch_row, switch_row_with, tab_page, Row,
};
use super::state::Prefs;
use super::TabEnv;
use crate::dialogs::settings_activity_filters::{self, FilterSurface};

pub fn view(env: &TabEnv, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| VrTab::new(env.clone(), window, cx)).into()
}

const IS_LINUX: bool = cfg!(target_os = "linux");

const TOAST_OPTIONS: [(&str, &str); 4] = [
    (
        "Never",
        "view.settings.notifications.notifications.conditions.never",
    ),
    (
        "Game Running",
        "view.settings.notifications.notifications.conditions.inside_vrchat",
    ),
    (
        "Game Closed",
        "view.settings.notifications.notifications.conditions.outside_vrchat",
    ),
    (
        "Always",
        "view.settings.notifications.notifications.conditions.always",
    ),
];
const HMD_START_MODES: [(&str, &str); 2] = [
    (
        "steamvr",
        "view.settings.vr.hmd_notifications.start_when_steamvr",
    ),
    (
        "vrchatVrMode",
        "view.settings.vr.hmd_notifications.start_when_vrchat_vr_mode",
    ),
];
const HMD_POSITIONS: [(&str, &str); 3] = [
    ("top", "view.settings.vr.hmd_notifications.position_top"),
    (
        "center",
        "view.settings.vr.hmd_notifications.position_center",
    ),
    (
        "bottom",
        "view.settings.vr.hmd_notifications.position_bottom",
    ),
];
const HMD_STYLES: [(&str, &str); 2] = [
    (
        "standard",
        "view.settings.vr.hmd_notifications.style_standard",
    ),
    (
        "compact",
        "view.settings.vr.hmd_notifications.style_compact",
    ),
];
const WRIST_START_MODES: [(&str, &str); 2] = [
    (
        "steamvr",
        "view.settings.vr.wrist_overlay.start_when_steamvr",
    ),
    (
        "vrchatVrMode",
        "view.settings.vr.wrist_overlay.start_when_vrchat_vr_mode",
    ),
];
const WRIST_BUTTONS: [(&str, &str); 2] = [
    ("grip", "view.settings.vr.wrist_overlay.overlay_button_grip"),
    ("menu", "view.settings.vr.wrist_overlay.overlay_button_menu"),
];
const WRIST_HANDS: [(&str, &str); 3] = [
    ("left", "view.settings.vr.wrist_overlay.display_on_left"),
    ("right", "view.settings.vr.wrist_overlay.display_on_right"),
    ("both", "view.settings.vr.wrist_overlay.display_on_both"),
];
const WRIST_SIZES: [(&str, &str); 3] = [
    ("compact", "view.settings.vr.wrist_overlay.size_compact"),
    ("normal", "view.settings.vr.wrist_overlay.size_normal"),
    ("large", "view.settings.vr.wrist_overlay.size_large"),
];

/// `secondsInputToMilliseconds`: whole seconds (`parseInt`) as clamped
/// milliseconds, or `fallback` when not a number.
fn seconds_to_ms(value: &str, min: i64, max: i64, fallback: i64) -> i64 {
    let value = value.trim();
    let end = value
        .char_indices()
        .find(|(ix, c)| !(c.is_ascii_digit() || (*ix == 0 && (*c == '-' || *c == '+'))))
        .map_or(value.len(), |(ix, _)| ix);
    match value[..end].parse::<i64>() {
        Ok(seconds) => (seconds.saturating_mul(1000)).clamp(min, max),
        Err(_) => fallback,
    }
}

fn options(items: &[(&str, &str)], cx: &App) -> Vec<(String, SharedString)> {
    items
        .iter()
        .map(|(value, key)| (value.to_string(), t(key, cx)))
        .collect()
}

fn reset_to(prefs: &Prefs, key: &'static str) -> impl Fn(&mut Window, &mut App) + 'static {
    let prefs = prefs.clone();
    move |_, cx| prefs.reset(key, cx)
}

/// A select row over a string preference, with the field's reset.
fn string_select(
    prefs: &Prefs,
    setting_id: &'static str,
    label: SharedString,
    items: &[(&str, &str)],
    key: &'static str,
    cx: &App,
) -> Row {
    let write = prefs.clone();
    select_row(
        prefs,
        setting_id,
        label,
        options(items, cx),
        &prefs.string(key, cx),
        move |value, _, cx| write.set_string(key, value, cx),
    )
    .on_reset(reset_to(prefs, key))
}

struct VrTab {
    env: TabEnv,
    prefs: Prefs,
    timeout: Entity<InputState>,
    hmd_timeout: Entity<InputState>,
    /// `useVrOverlayTestStore`.
    test_mode: bool,
    test_pending: bool,
    /// An opacity slider's value while it is dragged (`draft…Opacity`).
    opacity_drafts: std::collections::HashMap<&'static str, i64>,
    _subscriptions: Vec<Subscription>,
}

impl VrTab {
    fn new(env: TabEnv, window: &mut Window, cx: &mut Context<Self>) -> Self {
        env.watch(cx);
        let prefs = env.prefs.clone();
        let timeout = fields::number_state(
            (prefs.int("notificationTimeout", cx) / 1000).max(0),
            window,
            cx,
        );
        let hmd_timeout = fields::number_state(
            (prefs.int("hmdNotificationTimeout", cx) / 1000).max(1),
            window,
            cx,
        );
        let subscriptions = vec![
            fields::on_commit(&timeout, window, cx, |this, text, window, cx| {
                // `saveNotificationTimeoutSeconds`: 0..=600 s, fallback 3 s.
                let ms = seconds_to_ms(&text, 0, 600_000, 3000);
                this.prefs.set_int("notificationTimeout", ms, cx);
                this.show_seconds(&this.timeout.clone(), ms, window, cx);
            }),
            fields::on_commit(&hmd_timeout, window, cx, |this, text, window, cx| {
                // `saveHmdNotificationTimeoutSeconds`: 1..=30 s, fallback 5 s.
                let ms = seconds_to_ms(&text, 1000, 30_000, 5000);
                this.prefs.set_int("hmdNotificationTimeout", ms, cx);
                this.show_seconds(&this.hmd_timeout.clone(), ms, window, cx);
            }),
        ];
        Self {
            env,
            prefs,
            timeout,
            hmd_timeout,
            test_mode: false,
            test_pending: false,
            opacity_drafts: Default::default(),
            _subscriptions: subscriptions,
        }
    }

    fn show_seconds(
        &self,
        input: &Entity<InputState>,
        ms: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        input.update(cx, |input, cx| {
            input.set_value((ms / 1000).to_string(), window, cx)
        });
    }

    /// A seconds field with its "s" suffix.
    fn seconds_row(
        &self,
        setting_id: &'static str,
        label: SharedString,
        state: &Entity<InputState>,
        (min, max): (f64, f64),
        key: &'static str,
        cx: &mut Context<Self>,
    ) -> Row {
        let muted = theme(cx).palette().get("muted-foreground");
        let prefs = self.prefs.clone();
        let state = state.clone();
        let default_ms = super::state::default_int(key);
        Row::new(&self.prefs, Some(setting_id), label)
            .on_reset(move |window, cx| {
                prefs.reset(key, cx);
                state.update(cx, |input, cx| {
                    input.set_value((default_ms / 1000).to_string(), window, cx)
                });
            })
            .control(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        NumberField::new(
                            (gpui::ElementId::from(setting_id), "number"),
                            self.field(key),
                        )
                        .min(min)
                        .max(max)
                        .step(1.)
                        .width(128.),
                    )
                    .child(
                        div()
                            .w(px(32.))
                            .text_size(px(text::SM))
                            .text_color(muted)
                            .child("s"),
                    ),
            )
    }

    fn field(&self, key: &str) -> &Entity<InputState> {
        if key == "notificationTimeout" {
            &self.timeout
        } else {
            &self.hmd_timeout
        }
    }

    /// An opacity slider row (0..=100) with its percentage.
    fn opacity_row(
        &self,
        setting_id: &'static str,
        label: SharedString,
        key: &'static str,
        fallback: i64,
        cx: &mut Context<Self>,
    ) -> Row {
        let muted = theme(cx).palette().get("muted-foreground");
        let saved = self.prefs.int(key, cx).clamp(0, 100);
        let value = self.opacity_drafts.get(key).copied().unwrap_or(saved);
        let write = self.prefs.clone();
        // `roundedBoundedNumber`.
        let bounded = move |v: f32| {
            if v.is_finite() {
                (v.round() as i64).clamp(0, 100)
            } else {
                fallback
            }
        };
        let (draft_this, commit_this) = (cx.weak_entity(), cx.weak_entity());
        Row::new(&self.prefs, Some(setting_id), label)
            .on_reset(reset_to(&self.prefs, key))
            .control(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(12.))
                    .w(px(224.))
                    .child(
                        div().flex_1().child(
                            Slider::new(
                                (gpui::ElementId::from(setting_id), "slider"),
                                vec![value as f32],
                            )
                            .range(0., 100.)
                            .on_change(move |values, _, cx| {
                                if let Some(v) = values.first().copied() {
                                    let _ = draft_this.update(cx, |tab, cx| {
                                        tab.opacity_drafts.insert(key, bounded(v));
                                        cx.notify();
                                    });
                                }
                            })
                            .on_commit(move |values, _, cx| {
                                if let Some(v) = values.first().copied() {
                                    let _ = commit_this.update(cx, |tab, cx| {
                                        tab.opacity_drafts.remove(key);
                                        cx.notify();
                                    });
                                    write.set_int(key, bounded(v), cx);
                                }
                            }),
                        ),
                    )
                    .child(
                        div()
                            .w(px(40.))
                            .flex()
                            .justify_end()
                            .text_size(px(text::SM))
                            .text_color(muted)
                            .child(format!("{value}%")),
                    ),
            )
    }

    fn filters_row(
        &self,
        setting_id: &'static str,
        label: SharedString,
        surface: FilterSurface,
        cx: &App,
    ) -> Row {
        let prefs = self.prefs.clone();
        button_row(
            &self.prefs,
            Some(setting_id),
            label,
            t("common.actions.configure", cx),
            move |window, cx| settings_activity_filters::open(surface, &prefs, window, cx),
        )
    }

    // ---- Cards

    fn notifications_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        let vr_enabled = p.bool("xsNotifications", cx)
            || (!IS_LINUX
                && (p.bool("ovrtHudNotifications", cx) || p.bool("ovrtWristNotifications", cx)))
            || p.bool("hmdNotificationsEnabled", cx);
        let prefix = "view.settings.notifications.notifications.vr_notifications";
        let when = string_select(
            p,
            "vr.notifications.when-to-display",
            t(&format!("{prefix}.when_to_display"), cx),
            &TOAST_OPTIONS,
            "overlayToast",
            cx,
        )
        .description(t(
            &if IS_LINUX {
                format!("{prefix}.when_to_display_description_linux")
            } else {
                format!("{prefix}.when_to_display_description")
            },
            cx,
        ))
        .disabled(!vr_enabled);

        let mut card = card("vr.notifications", t(&format!("{prefix}.header"), cx), cx)
            .row(when)
            .row(switch_row(
                p,
                "vr.notifications.xsoverlay",
                t(
                    &if IS_LINUX {
                        format!("{prefix}.wayvr_notifications")
                    } else {
                        format!("{prefix}.xsoverlay_notifications")
                    },
                    cx,
                ),
                "xsNotifications",
                cx,
            ));
        if !IS_LINUX {
            card = card
                .row(switch_row(
                    p,
                    "vr.notifications.ovrtoolkit-hud",
                    t(&format!("{prefix}.ovrtoolkit_hud_notifications"), cx),
                    "ovrtHudNotifications",
                    cx,
                ))
                .row(switch_row(
                    p,
                    "vr.notifications.ovrtoolkit-wrist",
                    t(&format!("{prefix}.ovrtoolkit_wrist_notifications"), cx),
                    "ovrtWristNotifications",
                    cx,
                ));
        }
        card.row(self.filters_row(
            "vr.notifications.filters",
            t(&format!("{prefix}.notification_filters"), cx),
            FilterSurface::Vr,
            cx,
        ))
        .row(switch_row(
            p,
            "vr.notifications.user-images",
            t(&format!("{prefix}.user_images"), cx),
            "imageNotifications",
            cx,
        ))
        .row(self.seconds_row(
            "vr.notifications.timeout",
            t(&format!("{prefix}.notification_timeout"), cx),
            &self.timeout,
            (0., 600.),
            "notificationTimeout",
            cx,
        ))
        .row(self.opacity_row(
            "vr.notifications.opacity",
            t(&format!("{prefix}.notification_opacity"), cx),
            "notificationOpacity",
            100,
            cx,
        ))
        .into_any_element()
    }

    fn hmd_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        let k = |name: &str| format!("view.settings.vr.hmd_notifications.{name}");
        card("vr.hmd", t(&k("header"), cx), cx)
            .row(switch_row(
                p,
                "vr.hmd.enabled",
                t(&k("hmd_notifications"), cx),
                "hmdNotificationsEnabled",
                cx,
            ))
            .row(string_select(
                p,
                "vr.hmd.start-mode",
                t(&k("start_when"), cx),
                &HMD_START_MODES,
                "hmdNotificationStartMode",
                cx,
            ))
            .row(string_select(
                p,
                "vr.hmd.position",
                t(&k("position"), cx),
                &HMD_POSITIONS,
                "hmdNotificationPosition",
                cx,
            ))
            .row(string_select(
                p,
                "vr.hmd.style",
                t(&k("style"), cx),
                &HMD_STYLES,
                "hmdNotificationStyle",
                cx,
            ))
            .row(switch_row(
                p,
                "vr.hmd.friend-icons",
                t(&k("friend_icons"), cx),
                "hmdNotificationAvatars",
                cx,
            ))
            .row(switch_row(
                p,
                "vr.hmd.tracker-disconnect",
                t(&k("tracker_disconnect"), cx),
                "hmdNotificationTrackerDisconnect",
                cx,
            ))
            .row(self.seconds_row(
                "vr.hmd.timeout",
                t(&k("timeout"), cx),
                &self.hmd_timeout,
                (1., 30.),
                "hmdNotificationTimeout",
                cx,
            ))
            .row(self.opacity_row(
                "vr.hmd.opacity",
                t(&k("opacity"), cx),
                "hmdNotificationOpacity",
                90,
                cx,
            ))
            .row(self.filters_row(
                "vr.hmd.filters",
                t(&k("filters"), cx),
                FilterSurface::Hmd,
                cx,
            ))
            .into_any_element()
    }

    /// `saveWristOverlayEnabled`: the host starts or stops the overlay and
    /// stores `wristOverlayEnabled`; the snapshot follows the host's answer.
    fn wrist_enabled_row(&self, label: SharedString, cx: &App) -> Row {
        let prefs = self.prefs.clone();
        let session = self.env.session.clone();
        switch_row_with(
            &self.prefs,
            "vr.wrist.enabled",
            label,
            self.prefs.bool("wristOverlayEnabled", cx),
            move |value, _, cx| {
                let Some(backend) = session.read(cx).backend.clone() else {
                    prefs.set_bool("wristOverlayEnabled", value, cx);
                    return;
                };
                let prefs = prefs.clone();
                cx.spawn(async move |cx| {
                    let saved = backend
                        .call(move |h| h.set_vr_overlay_enabled(value).map(|s| s.enabled))
                        .await;
                    if let Some(Ok(enabled)) = saved {
                        cx.update(|cx| prefs.set_bool("wristOverlayEnabled", enabled, cx));
                    }
                })
                .detach();
            },
        )
    }

    fn wrist_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        let k = |name: &str| format!("view.settings.vr.wrist_overlay.{name}");
        card("vr.wrist", t(&k("header"), cx), cx)
            .row(self.wrist_enabled_row(t(&k("wrist_feed_overlay"), cx), cx))
            .row(string_select(
                p,
                "vr.wrist.start-mode",
                t(&k("start_when"), cx),
                &WRIST_START_MODES,
                "wristOverlayStartMode",
                cx,
            ))
            .row(string_select(
                p,
                "vr.wrist.button",
                t(&k("overlay_button"), cx),
                &WRIST_BUTTONS,
                "wristOverlayButton",
                cx,
            ))
            .row(string_select(
                p,
                "vr.wrist.hand",
                t(&k("display_on"), cx),
                &WRIST_HANDS,
                "wristOverlayHand",
                cx,
            ))
            .row(string_select(
                p,
                "vr.wrist.size",
                t(&k("size"), cx),
                &WRIST_SIZES,
                "wristOverlaySize",
                cx,
            ))
            .row(switch_row(
                p,
                "vr.wrist.dark-background",
                t(&k("dark_background"), cx),
                "wristOverlayDarkBackground",
                cx,
            ))
            .row(switch_row(
                p,
                "vr.wrist.hide-private-worlds",
                t(&k("hide_private_worlds"), cx),
                "wristOverlayHidePrivateWorlds",
                cx,
            ))
            .row(switch_row(
                p,
                "vr.wrist.device-status",
                t(&k("vr_device_status"), cx),
                "wristOverlayShowDevices",
                cx,
            ))
            .row(switch_row(
                p,
                "vr.wrist.battery-percent",
                t(&k("battery_percentage"), cx),
                "wristOverlayShowBatteryPercent",
                cx,
            ))
            .row(switch_row(
                p,
                "vr.wrist.show-seconds",
                t(&k("show_seconds"), cx),
                "wristOverlayShowSeconds",
                cx,
            ))
            .row(self.filters_row(
                "vr.wrist.notifications",
                t(&k("wrist_feed_notifications"), cx),
                FilterSurface::Wrist,
                cx,
            ))
            .into_any_element()
    }

    /// `setVrOverlayTestMode` (`appVrOverlayTestModeSet`): the switch is
    /// disabled while a change is pending, or when SteamVR is not running and
    /// the mode is off.
    fn test_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let steamvr = self.env.session.read(cx).steamvr_running;
        let disabled = self.test_pending || (!self.test_mode && !steamvr);
        let this = cx.entity().downgrade();
        let session = self.env.session.clone();
        let mut row = switch_row_with(
            &self.prefs,
            "vr.test.force-display",
            t("view.settings.vr.test_mode.force_display", cx),
            self.test_mode,
            move |value, _, cx| {
                let Some(backend) = session.read(cx).backend.clone() else {
                    return;
                };
                if this
                    .update(cx, |tab, cx| {
                        if tab.test_pending {
                            return false;
                        }
                        tab.test_pending = true;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    let this = this.clone();
                    cx.spawn(async move |cx| {
                        let result = backend
                            .call(move |h| h.set_vr_overlay_test_mode(value).map(|s| s.test_mode))
                            .await;
                        let _ = this.update(cx, |tab, cx| {
                            if let Some(Ok(mode)) = result {
                                tab.test_mode = mode;
                            }
                            tab.test_pending = false;
                            cx.notify();
                        });
                    })
                    .detach();
                }
            },
        )
        .disabled(disabled);
        if disabled && !self.test_mode {
            row = row.description(t("view.settings.vr.test_mode.requires_steamvr", cx));
        }
        card("vr.test", t("view.settings.vr.test_mode.header", cx), cx)
            .description(t("view.settings.vr.test_mode.description", cx))
            .row(row)
            .into_any_element()
    }
}

impl Render for VrTab {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cards = vec![
            self.notifications_card(cx),
            self.hmd_card(cx),
            self.wrist_card(cx),
            self.test_card(cx),
        ];
        tab_page("settings-vr", cards)
    }
}
