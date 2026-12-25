//! The Integrations tab (`SettingsIntegrationsTab.tsx`,
//! `IntegrationApiSettingsGroup.tsx` and the dialogs it opens:
//! `TranslationApiDialog`, `YoutubeApiDialog`, `AvatarProviderDialog`).
//! The Integration API card is `integrations_api.rs`.
//!
//! The Discord presence switches and the translation and YouTube switches
//! are stored through [`Prefs`] in the TSX's config keys. Writing a Discord
//! setting asks the runtime to reconcile the presence (`requestDiscordReconcile`),
//! and turning presence on first disables VRChat's own rich presence in its
//! config file, as `setDiscordBoolPreference` does. The keys of the YouTube
//! and translation APIs and the avatar providers are written by their
//! dialogs. The MCP server card of the TSX belongs to the AI tab.

use gpui::{div, prelude::*, AnyElement, AnyView, App, Context, Entity, Subscription, Window};
use gpui_component::input::InputState;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use super::fields::{self, button_row, card, switch_row, tab_page, Row};
use super::state::{default_str, Prefs};
use super::{integrations_api, TabEnv};
use crate::dialogs::settings_avatar_provider::{self, AvatarProviderModel};
use crate::dialogs::{settings_translation_api, settings_youtube_api};
use crate::entity::actions::toast;
use crate::session::Session;

/// `maxLength={128}` of the listening text.
const LISTENING_TEXT_MAX: usize = 128;

pub fn view(env: &TabEnv, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| IntegrationsTab::new(env.clone(), window, cx))
        .into()
}

struct IntegrationsTab {
    env: TabEnv,
    prefs: Prefs,
    listening_text: Entity<InputState>,
    /// The language the placeholder was set in.
    locale: &'static str,
    avatar: Entity<AvatarProviderModel>,
    api: Entity<integrations_api::ApiCard>,
    _subscriptions: Vec<Subscription>,
}

impl IntegrationsTab {
    fn new(env: TabEnv, window: &mut Window, cx: &mut Context<Self>) -> Self {
        env.watch(cx);
        let prefs = env.prefs.clone();
        let placeholder = t(
            "view.settings.discord_presence.discord_presence.listening_text_placeholder",
            cx,
        );
        let listening_text = fields::text_state(
            &placeholder,
            &prefs.string("discordListeningText", cx),
            window,
            cx,
        );
        let mut subscriptions = vec![fields::on_commit(
            &listening_text,
            window,
            cx,
            |this, text, window, cx| this.save_listening_text(&text, window, cx),
        )];
        let avatar = AvatarProviderModel::shared(env.session.clone(), cx);
        subscriptions.push(cx.observe(&avatar, |_, _, cx| cx.notify()));
        let api = integrations_api::new(&env, window, cx);
        Self {
            env,
            prefs,
            listening_text,
            locale: vrcx_0_native_kit::i18n::current_locale(cx),
            avatar,
            api,
            _subscriptions: subscriptions,
        }
    }

    /// `saveDiscordListeningText`: the trimmed text, only when it changed.
    fn save_listening_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let value: String = text.trim().chars().take(LISTENING_TEXT_MAX).collect();
        self.listening_text
            .update(cx, |input, cx| input.set_value(value.clone(), window, cx));
        if value == self.prefs.string("discordListeningText", cx) {
            return;
        }
        self.prefs.set_string("discordListeningText", &value, cx);
        request_discord_reconcile(&self.env.session, cx);
    }

    /// One Discord switch row. `inverted` rows store the opposite of what
    /// the switch shows (`discordHidePlayerCount` is "show player count").
    fn discord_row(
        &self,
        id: &'static str,
        label_key: &str,
        description_key: Option<&str>,
        pref: &'static str,
        inverted: bool,
        cx: &App,
    ) -> Row {
        let prefs = self.prefs.clone();
        let session = self.env.session.clone();
        let stored = prefs.bool(pref, cx);
        let row = fields::switch_row_with(
            &self.prefs,
            id,
            t(
                &format!("view.settings.discord_presence.discord_presence.{label_key}"),
                cx,
            ),
            stored != inverted,
            move |value, _, cx| set_discord_bool(&prefs, &session, pref, value != inverted, cx),
        );
        match description_key {
            Some(key) => row.description(t(
                &format!("view.settings.discord_presence.discord_presence.{key}"),
                cx,
            )),
            None => row,
        }
    }

    fn discord_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let prefs = self.prefs.clone();
        let session = self.env.session.clone();
        let input = self.listening_text.clone();
        let listening = Row::new(
            &prefs,
            Some("integrations.discord.listening-text"),
            t(
                "view.settings.discord_presence.discord_presence.listening_text",
                cx,
            ),
        )
        .description(t(
            "view.settings.discord_presence.discord_presence.listening_text_description",
            cx,
        ))
        .on_reset({
            let prefs = prefs.clone();
            move |window, cx| {
                let value = default_str("discordListeningText");
                prefs.set_string("discordListeningText", value, cx);
                input.update(cx, |i, cx| i.set_value(value, window, cx));
                request_discord_reconcile(&session, cx);
            }
        })
        .control(vrcx_0_native_kit::input::TextInput::new(&self.listening_text).width(240.));

        card(
            "integrations.discord",
            t("view.settings.discord_presence.discord_presence.header", cx),
            cx,
        )
        // The TSX description is a link that opens the VRChat config
        // dialog, which the native app does not have: plain text.
        .row(self.discord_row(
            "integrations.discord.enabled",
            "enable",
            Some("enable_tooltip"),
            "discordActive",
            false,
            cx,
        ))
        .row(self.discord_row(
            "integrations.discord.world-integration",
            "world_integration",
            Some("world_integration_tooltip"),
            "discordWorldIntegration",
            false,
            cx,
        ))
        .row(self.discord_row(
            "integrations.discord.instance",
            "instance_type_player_count",
            None,
            "discordInstance",
            false,
            cx,
        ))
        .row(self.discord_row(
            "integrations.discord.show-player-count",
            "show_player_count",
            None,
            "discordHidePlayerCount",
            true,
            cx,
        ))
        .row(self.discord_row(
            "integrations.discord.show-platform",
            "show_current_platform",
            None,
            "discordShowPlatform",
            false,
            cx,
        ))
        .row(self.discord_row(
            "integrations.discord.show-private-details",
            "show_details_in_private",
            None,
            "discordHideInvite",
            true,
            cx,
        ))
        .row(self.discord_row(
            "integrations.discord.join-button",
            "join_button",
            Some("join_button_description"),
            "discordJoinButton",
            false,
            cx,
        ))
        .row(self.discord_row(
            "integrations.discord.show-images",
            "show_images",
            None,
            "discordHideImage",
            true,
            cx,
        ))
        .row(self.discord_row(
            "integrations.discord.world-name-as-status",
            "display_world_name_as_discord_status",
            None,
            "discordWorldNameAsDiscordStatus",
            false,
            cx,
        ))
        .row(self.discord_row(
            "integrations.discord.listening-mode",
            "listening_mode",
            Some("listening_mode_description"),
            "discordListeningMode",
            false,
            cx,
        ))
        .row(listening)
        .into_any_element()
    }

    fn translation_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let session = self.env.session.clone();
        card(
            "integrations.translation",
            t("view.settings.advanced.advanced.translation_api.header", cx),
            cx,
        )
        .description(t(
            "view.settings.advanced.advanced.translation_api.enable_tooltip",
            cx,
        ))
        .row(switch_row(
            &self.prefs,
            "integrations.translation.enabled",
            t("view.settings.advanced.advanced.translation_api.enable", cx),
            "translationAPI",
            cx,
        ))
        .row(button_row(
            &self.prefs,
            Some("integrations.translation.api-key"),
            t(
                "view.settings.advanced.advanced.translation_api.translation_api_key",
                cx,
            ),
            t("common.actions.configure", cx),
            move |window, cx| settings_translation_api::open(&session, window, cx),
        ))
        .into_any_element()
    }

    fn youtube_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let session = self.env.session.clone();
        card(
            "integrations.youtube",
            t("view.settings.advanced.advanced.youtube_api.header", cx),
            cx,
        )
        .description(t(
            "view.settings.advanced.advanced.youtube_api.enable_tooltip",
            cx,
        ))
        .row(switch_row(
            &self.prefs,
            "integrations.youtube.enabled",
            t("view.settings.advanced.advanced.youtube_api.enable", cx),
            "youtubeAPI",
            cx,
        ))
        .row(button_row(
            &self.prefs,
            Some("integrations.youtube.api-key"),
            t(
                "view.settings.advanced.advanced.youtube_api.youtube_api_key",
                cx,
            ),
            t("common.actions.configure", cx),
            move |window, cx| settings_youtube_api::open(&session, window, cx),
        ))
        .into_any_element()
    }

    fn remote_database_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let enabled = self.avatar.read(cx).enabled;
        let model = self.avatar.clone();
        let dialog_model = self.avatar.clone();
        card(
            "integrations.remote-database",
            t("view.settings.advanced.advanced.remote_database.header", cx),
            cx,
        )
        .description(t(
            "view.settings.advanced.advanced.remote_database.enable_description",
            cx,
        ))
        .row(fields::switch_row_with(
            &self.prefs,
            "integrations.remote-database.enabled",
            t("view.settings.advanced.advanced.remote_database.enable", cx),
            enabled,
            move |value, _, cx| model.update(cx, |m, cx| m.set_enabled(value, cx)),
        ))
        .row(button_row(
            &self.prefs,
            Some("integrations.remote-database.providers"),
            t(
                "view.settings.advanced.advanced.remote_database.avatar_database_provider",
                cx,
            ),
            t("common.actions.configure", cx),
            move |window, cx| settings_avatar_provider::open(&dialog_model, window, cx),
        ))
        .into_any_element()
    }
}

/// `requestDiscordReconcile`: asks the runtime to re-send the presence.
fn request_discord_reconcile(session: &Entity<Session>, cx: &mut App) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    cx.spawn(async move |_| {
        let _ = backend
            .call(|h| {
                h.request_discord_reconcile();
            })
            .await;
    })
    .detach();
}

/// `setDiscordBoolPreference`: turning presence on first disables VRChat's
/// own rich presence (and stops if that fails); then the value is stored and
/// the presence reconciled.
fn set_discord_bool(
    prefs: &Prefs,
    session: &Entity<Session>,
    key: &'static str,
    value: bool,
    cx: &mut App,
) {
    if key != "discordActive" || !value {
        prefs.set_bool(key, value, cx);
        request_discord_reconcile(session, cx);
        return;
    }
    let Some(backend) = session.read(cx).backend.clone() else {
        prefs.set_bool(key, value, cx);
        return;
    };
    let (prefs, session) = (prefs.clone(), session.clone());
    cx.spawn(async move |cx| {
        let result = backend
            .call(|_| {
                vrcx_0_host_desktop::shell_actions::disable_vrchat_rich_presence()
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|| Err(String::new()));
        cx.update(|cx| match result {
            Ok(()) => {
                prefs.set_bool(key, true, cx);
                request_discord_reconcile(&session, cx);
            }
            Err(message) if !message.is_empty() => toast(ToastKind::Error, message, cx),
            Err(_) => {}
        });
    })
    .detach();
}

impl Render for IntegrationsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if fields::locale_changed(&mut self.locale, cx) {
            let text = t(
                "view.settings.discord_presence.discord_presence.listening_text_placeholder",
                cx,
            );
            self.listening_text
                .update(cx, |s, cx| s.set_placeholder(text, window, cx));
        }
        let cards = vec![
            self.discord_card(cx),
            self.translation_card(cx),
            self.youtube_card(cx),
            self.remote_database_card(cx),
            div().w_full().child(self.api.clone()).into_any_element(),
        ];
        tab_page("settings-integrations", cards)
    }
}
