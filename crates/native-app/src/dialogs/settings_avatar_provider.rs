//! `AvatarProviderDialog` + `useAvatarProviderConfig` +
//! `avatarSearchProviderRepository` (config part): the avatar search
//! providers and their enable switch. Stored as `VRCX_avatarRemoteDatabase`,
//! `VRCX_avatarRemoteDatabaseProviderList` (a JSON string array) and
//! `VRCX_avatarRemoteDatabaseProvider` (the selected provider).
//!
//! [`AvatarProviderModel`] is the shared state: the Search page, the
//! Integrations tab's "Remote database" card and this dialog all read and
//! write the one instance [`AvatarProviderModel::shared`] returns.

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, EntityId, Global, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::json;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::host;
use super::settings_integration_ui::{field, footer, header, width_lg};
use crate::entity::actions::toast;
use crate::revisions::{self, Topic};
use crate::session::Session;

const DIALOG: &str = "settings-avatar-provider";

/// `AVTRDB_AVATAR_SEARCH_URL`.
const DEFAULT_PROVIDER: &str = "https://api.avtrdb.com/v3/avatar/search/vrcx";

/// `normalizeProviderList`: trims, drops empty and retired providers, maps
/// the old AvtrDB endpoints to the current one and removes duplicates.
fn normalize_providers(values: &[String]) -> Vec<String> {
    let mut providers: Vec<String> = Vec::new();
    for value in values {
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        let value = match value {
            "https://avtr.just-h.party/vrcx_search.php" => continue,
            "https://api.avtrdb.com/v1/avatar/search/vrcx"
            | "https://api.avtrdb.com/v2/avatar/search/vrcx" => DEFAULT_PROVIDER,
            other => other,
        };
        if !providers.iter().any(|p| p == value) {
            providers.push(value.to_string());
        }
    }
    providers
}

/// The selected provider while it is still listed, else the first one.
fn selected_or_first(providers: &[String], selected: String) -> String {
    if providers.contains(&selected) {
        selected
    } else {
        providers.first().cloned().unwrap_or_default()
    }
}

/// `AvatarSearchProviderConfig`.
pub struct AvatarProviderModel {
    session: Entity<Session>,
    pub enabled: bool,
    pub providers: Vec<String>,
    pub selected: String,
}

/// The session's model.
struct Shared(EntityId, Entity<AvatarProviderModel>);

impl Global for Shared {}

impl AvatarProviderModel {
    /// The one model of `session`, created on first use.
    pub fn shared(session: Entity<Session>, cx: &mut App) -> Entity<Self> {
        if let Some(Shared(id, model)) = cx.try_global::<Shared>() {
            if *id == session.entity_id() {
                return model.clone();
            }
        }
        let id = session.entity_id();
        // Without a backend nothing can be loaded: do not keep that one.
        let loads = session.read(cx).backend.is_some();
        let model = cx.new(|cx| Self::new(session, cx));
        if loads {
            cx.set_global(Shared(id, model.clone()));
        }
        model
    }

    /// Creates the model with the repository's defaults and loads the stored
    /// config (`getConfig`).
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let model = Self {
            session: session.clone(),
            enabled: true,
            providers: Vec::new(),
            selected: String::new(),
        };
        let Some(backend) = session.read(cx).backend.clone() else {
            return model;
        };
        cx.spawn(async move |this, cx| {
            let stored = backend
                .call(|h| {
                    (
                        h.config_bool("avatarRemoteDatabase", true),
                        h.config_string(
                            "avatarRemoteDatabaseProviderList",
                            &json!([DEFAULT_PROVIDER]).to_string(),
                        ),
                        h.config_string("avatarRemoteDatabaseProvider", ""),
                    )
                })
                .await;
            let Some((enabled, list, selected)) = stored else {
                // The backend call did not answer.
                let _ = this.update(cx, |_, cx| {
                    let title = t("view.settings.toast.failed_to_load_settings", cx);
                    toast(ToastKind::Error, title, cx);
                });
                return;
            };
            let _ = this.update(cx, |model, cx| {
                // `safeJsonParse`, else the default list.
                let mut parsed: Vec<String> = serde_json::from_str(&list)
                    .unwrap_or_else(|_| vec![DEFAULT_PROVIDER.to_string()]);
                let selected = selected.trim().to_string();
                if !selected.is_empty() && !parsed.contains(&selected) {
                    parsed.push(selected.clone());
                }
                let providers = normalize_providers(&parsed);
                if providers != parsed {
                    model.session.update(cx, |s, cx| {
                        s.set_config(
                            vec![(
                                "VRCX_avatarRemoteDatabaseProviderList",
                                json!(providers).to_string(),
                            )],
                            cx,
                        );
                    });
                }
                model.selected = selected_or_first(&providers, selected);
                model.enabled = enabled && !providers.is_empty();
                model.providers = providers;
                cx.notify();
            });
        })
        .detach();
        model
    }

    /// `saveConfig`: normalizes and stores the list, the switch (off when
    /// the list is empty) and the selected provider. The backend refuses
    /// providers that are not HTTP(S) endpoints, so does this.
    pub fn save(
        &mut self,
        enabled: bool,
        providers: &[String],
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let providers = normalize_providers(providers);
        if providers
            .iter()
            .any(|p| vrcx_0_contracts::external_api::request_origin(p).is_none())
        {
            return Err(
                "VRCX_avatarRemoteDatabaseProviderList contains a non-HTTP(S) endpoint.".into(),
            );
        }
        let selected = selected_or_first(&providers, self.selected.clone());
        let enabled = enabled && !providers.is_empty();
        self.session.update(cx, |s, cx| {
            s.set_config(
                vec![
                    (
                        "VRCX_avatarRemoteDatabaseProviderList",
                        json!(providers).to_string(),
                    ),
                    (
                        "VRCX_avatarRemoteDatabase",
                        if enabled { "true" } else { "false" }.to_string(),
                    ),
                    ("VRCX_avatarRemoteDatabaseProvider", selected.clone()),
                ],
                cx,
            );
        });
        self.enabled = enabled;
        self.providers = providers;
        self.selected = selected;
        revisions::bump(Topic::AvatarProviders, cx);
        cx.notify();
        Ok(())
    }

    /// `saveAvatarProviderEnabled`.
    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let list = self.providers.clone();
        if let Err(message) = self.save(enabled, &list, cx) {
            toast(ToastKind::Error, message, cx);
        }
    }
}

/// Whether closing has something to save: a field edited but not committed
/// by blur, or an entry the list would not keep.
fn unsaved_on_close(edited: bool, providers: &[String]) -> bool {
    edited || normalize_providers(providers) != providers
}

struct AvatarDialog {
    model: Entity<AvatarProviderModel>,
    /// A field changed since the last save.
    edited: bool,
    inputs: Vec<Entity<InputState>>,
    _model_watch: Subscription,
    _input_subscriptions: Vec<Subscription>,
}

/// Opens the dialog (`setAvatarProviderDialogOpen(true)`).
pub fn open(model: &Entity<AvatarProviderModel>, window: &mut Window, cx: &mut App) {
    let model = model.clone();
    let dialog = cx.new(|cx| {
        let watch = cx.observe(&model, |_, _, cx| cx.notify());
        let mut dialog = AvatarDialog {
            model,
            edited: false,
            inputs: Vec::new(),
            _model_watch: watch,
            _input_subscriptions: Vec::new(),
        };
        dialog.rebuild(window, cx);
        dialog
    });
    let mut spec = host::DialogSpec::popover(width_lg).footer(move |_, cx| {
        footer(
            vec![
                Button::new("avatar-provider-ok", t("dialog.alertdialog.ok", cx))
                    .variant(ButtonVariant::Outline)
                    .on_click(|_, window, cx| host::close(DIALOG, window, cx))
                    .into_any_element(),
            ],
            cx,
        )
    });
    // A dialog closed with the field still focused gets no blur.
    let closing = dialog.clone();
    spec.on_close = Some(Box::new(move |_, cx| {
        closing.update(cx, |dialog, cx| dialog.save_on_close(cx));
    }));
    host::open(DIALOG, dialog, spec, window, cx);
}

impl AvatarDialog {
    /// One field per provider of the model's list.
    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let providers = self.model.read(cx).providers.clone();
        self.inputs.clear();
        self._input_subscriptions.clear();
        for (index, provider) in providers.iter().enumerate() {
            let input = vrcx_0_native_kit::input::input_state("", provider, window, cx);
            let subscription = cx.subscribe_in(
                &input,
                window,
                move |this: &mut AvatarDialog, input, event: &InputEvent, window, cx| match event {
                    // `updateAvatarProvider`.
                    InputEvent::Change => {
                        let text = input.read(cx).value().to_string();
                        this.edited = true;
                        this.model.update(cx, |m, _| {
                            if let Some(p) = m.providers.get_mut(index) {
                                *p = text;
                            }
                        });
                    }
                    // `saveAvatarProviderField`.
                    InputEvent::Blur => {
                        let text = input.read(cx).value().to_string();
                        this.save_field(index, text, window, cx);
                    }
                    _ => {}
                },
            );
            self.inputs.push(input);
            self._input_subscriptions.push(subscription);
        }
        cx.notify();
    }

    /// Saves the list; the fields are rebuilt when saving changed the list
    /// (empty and duplicate entries are dropped).
    fn commit(
        &mut self,
        providers: Vec<String>,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edited = false;
        let result = self
            .model
            .update(cx, |m, cx| m.save(enabled, &providers, cx));
        if let Err(message) = result {
            toast(ToastKind::Error, message, cx);
        }
        let shown: Vec<String> = self
            .inputs
            .iter()
            .map(|i| i.read(cx).value().to_string())
            .collect();
        if shown != self.model.read(cx).providers {
            self.rebuild(window, cx);
        }
    }

    /// The save a blur would have made.
    fn save_on_close(&mut self, cx: &mut Context<Self>) {
        let (providers, enabled) = {
            let m = self.model.read(cx);
            (m.providers.clone(), m.enabled)
        };
        if !unsaved_on_close(std::mem::take(&mut self.edited), &providers) {
            return;
        }
        let enabled = enabled && providers.iter().any(|p| !p.trim().is_empty());
        let result = self
            .model
            .update(cx, |m, cx| m.save(enabled, &providers, cx));
        if let Err(message) = result {
            toast(ToastKind::Error, message, cx);
        }
    }

    fn save_field(
        &mut self,
        index: usize,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (mut providers, enabled) = {
            let m = self.model.read(cx);
            (m.providers.clone(), m.enabled)
        };
        if let Some(p) = providers.get_mut(index) {
            *p = value;
        }
        let enabled = enabled && providers.iter().any(|p| !p.trim().is_empty());
        self.commit(providers, enabled, window, cx);
    }

    /// `removeAvatarProvider`.
    fn remove(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (mut providers, enabled) = {
            let m = self.model.read(cx);
            (m.providers.clone(), m.enabled)
        };
        if index < providers.len() {
            providers.remove(index);
        }
        let enabled = enabled && !providers.is_empty();
        self.commit(providers, enabled, window, cx);
        // The list shrank, so the fields no longer line up.
        self.rebuild(window, cx);
    }

    /// `addAvatarProvider`: an empty entry, not stored until it has a URL.
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| {
            m.providers.push(String::new());
            cx.notify();
        });
        self.rebuild(window, cx);
    }
}

impl Render for AvatarDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let rows: Vec<AnyElement> = self
            .inputs
            .iter()
            .enumerate()
            .map(|(index, input)| {
                let label = t_with(
                    "view.settings.dynamic.value_value",
                    &[
                        (
                            "value",
                            t(
                                "view.settings.advanced.advanced.remote_database.avatar_database_provider",
                                cx,
                            )
                            .to_string(),
                        ),
                        ("value2", (index + 1).to_string()),
                    ],
                    cx,
                );
                field(
                    label,
                    None,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().flex_1().min_w_0().child(TextInput::new(input)))
                        .child(
                            Button::new(("avatar-provider-remove", index), "")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::IconSm)
                                .icon("trash-2")
                                .title(t("common.actions.remove", cx))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.remove(index, window, cx)
                                })),
                        ),
                    cx,
                )
            })
            .collect();
        let body: AnyElement = if rows.is_empty() {
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .min_h(px(112.))
                .rounded(vrcx_0_native_kit::theme::radius_lg())
                .border_1()
                .border_dashed()
                .border_color(p.get("border"))
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(icon("database", 20., p.get("muted-foreground")))
                .child(t("search.avatar.no_provider", cx))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .children(rows)
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("dialog.avatar_database_provider.header", cx),
                t("dialog.avatar_database_provider.description", cx),
                cx,
            ))
            .child(body)
            .child(field(
                t("dialog.avatar_database_provider.add_provider", cx),
                None,
                div().flex().child(
                    Button::new(
                        "avatar-provider-add",
                        t("dialog.avatar_database_provider.add_provider", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon("plus")
                    .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                ),
                cx,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_saves_only_what_blur_would_have_changed() {
        let stored = vec![DEFAULT_PROVIDER.to_string()];
        assert!(!unsaved_on_close(false, &stored));
        assert!(unsaved_on_close(true, &stored));
        assert!(unsaved_on_close(false, &[String::new()]));
    }
}
