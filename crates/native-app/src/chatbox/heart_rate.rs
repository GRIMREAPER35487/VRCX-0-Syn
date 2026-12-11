//! `ChatboxHeartRateCard` and its parameters dialog
//! (`ChatboxHeartRateParametersDialog`): connect a heart rate monitor, show
//! the reading, and choose the avatar parameter names it sends.

use std::rc::Rc;

use gpui::{div, prelude::*, Context, Entity, FontWeight, SharedString, Window};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant, Switch};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{
    HeartRateParameters, HeartRateParametersEditor, HeartRatePhase, HeartRateProblem,
    HeartRateStatus,
};
use super::ui::{settings_card, SettingsCardSpec, Synced};
use super::PageHandle;
use crate::dialogs::chrome::width_md;
use crate::dialogs::host;
use crate::dialogs::settings_activity_filters::footer;
use crate::dialogs::settings_integration_ui::header;
use crate::entity::actions::toast;
use crate::session::Session;

const DIALOG_ID: &str = "chatbox-heart-rate-parameters";

/// `heartRateStatusText`: the key of the status line. `waiting` and
/// `connected` take the device name as `{{device}}`.
pub fn status_text_key(status: Option<&HeartRateStatus>) -> &'static str {
    let Some(status) = status else {
        return "view.tools.chatbox.heart_rate.off";
    };
    match status.phase {
        HeartRatePhase::Unavailable => "view.tools.chatbox.heart_rate.unavailable",
        HeartRatePhase::Waiting => "view.tools.chatbox.heart_rate.waiting",
        HeartRatePhase::Connected => {
            if status.bpm.is_some_and(|bpm| bpm != 0) {
                "view.tools.chatbox.heart_rate.connected"
            } else {
                "view.tools.chatbox.heart_rate.no_reading"
            }
        }
        HeartRatePhase::Off => match status.problem {
            Some(HeartRateProblem::Incompatible) => "view.tools.chatbox.heart_rate.incompatible",
            Some(HeartRateProblem::PermissionDenied) => {
                "view.tools.chatbox.heart_rate.permission_denied"
            }
            None => "view.tools.chatbox.heart_rate.off",
        },
    }
}

/// `toDrafts` for one slot: the names joined with `", "`.
pub fn to_draft(names: &[String]) -> String {
    names.join(", ")
}

/// `toParameters` for one slot: split on commas, trimmed, empties dropped.
pub fn to_names(draft: &str) -> Vec<String> {
    draft
        .split(',')
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect()
}

pub struct HeartRateCard {
    page: PageHandle,
    session: Entity<Session>,
    pending: bool,
    open: Option<bool>,
}

impl HeartRateCard {
    pub fn new(page: PageHandle, session: Entity<Session>) -> Self {
        Self {
            page,
            session,
            pending: false,
            open: None,
        }
    }

    /// The effect on mount: `appHeartRateStatusGet`.
    pub fn on_show(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let page = self.page.clone();
        cx.spawn(async move |_, cx| {
            let value = backend
                .call(|h| serde_json::to_value(h.heart_rate().refreshed_status()).ok())
                .await
                .flatten();
            let Some(status) =
                value.and_then(|value| serde_json::from_value::<HeartRateStatus>(value).ok())
            else {
                return;
            };
            let _ = page.update(cx, |page, cx| page.set_heart_rate(status, cx));
        })
        .detach();
    }

    /// `appHeartRateConnectedSet` (`connected`) or
    /// `appHeartRateSendParametersSet`.
    fn save(
        &mut self,
        connect: Option<bool>,
        send_parameters: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.pending = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let value = backend
                .call(move |h| {
                    let heart = h.heart_rate();
                    let saved = match (connect, send_parameters) {
                        (Some(connected), _) => heart.set_connected(connected),
                        (None, Some(send)) => heart.set_send_parameters(send),
                        (None, None) => return None,
                    };
                    saved
                        .ok()
                        .and_then(|saved| serde_json::to_value(saved).ok())
                })
                .await
                .flatten();
            let status = value.and_then(|v| serde_json::from_value::<HeartRateStatus>(v).ok());
            let _ = this.update(cx, |this, cx| {
                this.pending = false;
                cx.notify();
                match status {
                    Some(status) => {
                        let _ = this
                            .page
                            .update(cx, |page, cx| page.set_heart_rate(status, cx));
                    }
                    None => toast(
                        ToastKind::Error,
                        t("view.tools.chatbox.heart_rate.save_failed", cx),
                        cx,
                    ),
                }
            });
        })
        .detach();
    }

    fn open_parameters(&self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.clone();
        let dialog = cx.new(|cx| ParametersDialog::new(session, window, cx));
        let footer_dialog = dialog.clone();
        host::open(
            DIALOG_ID,
            dialog,
            host::DialogSpec::popover(width_md).footer(move |_, cx| {
                let state = footer_dialog.read(cx);
                let (loaded, saving) = (state.loaded, state.saving);
                let reset = footer_dialog.clone();
                let save = footer_dialog.clone();
                footer(
                    vec![
                        Button::new("chatbox-hr-reset", t("common.actions.reset", cx))
                            .variant(ButtonVariant::Ghost)
                            .disabled(!loaded || saving)
                            .on_click(move |_, window, cx| {
                                reset.update(cx, |d, cx| d.reset(window, cx));
                            })
                            .into_any_element(),
                    ],
                    vec![
                        Button::new("chatbox-hr-cancel", t("common.actions.cancel", cx))
                            .variant(ButtonVariant::Outline)
                            .on_click(|_, window, cx| host::close(DIALOG_ID, window, cx))
                            .into_any_element(),
                        Button::new("chatbox-hr-save", t("common.actions.save", cx))
                            .disabled(!loaded || saving)
                            .on_click(move |_, window, cx| {
                                save.update(cx, |d, cx| d.save(window, cx));
                            })
                            .into_any_element(),
                    ],
                    cx,
                )
            }),
            window,
            cx,
        );
    }
}

impl Render for HeartRateCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self
            .page
            .read_with(cx, |page, _| page.heart_rate().cloned())
            .ok()
            .flatten();
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let phase = status.as_ref().map_or(HeartRatePhase::Off, |s| s.phase);
        let active = status.as_ref().is_some_and(|s| s.enabled);
        let unavailable = phase == HeartRatePhase::Unavailable && !active;
        let send_parameters = status.as_ref().is_none_or(|s| s.send_parameters);
        let bpm = if phase == HeartRatePhase::Connected {
            status.as_ref().and_then(|s| s.bpm).filter(|bpm| *bpm != 0)
        } else {
            None
        };
        let device: SharedString = status
            .as_ref()
            .and_then(|s| s.device_name.clone())
            .map(SharedString::from)
            .unwrap_or_else(|| t("view.tools.chatbox.heart_rate.device", cx));
        let status_text = t_with(
            status_text_key(status.as_ref()),
            &[("device", device.to_string())],
            cx,
        );
        let this = cx.entity();

        let connect = {
            let this = this.clone();
            Switch::new("chatbox-heart-rate-connect", active)
                .disabled(unavailable || self.pending)
                .on_change(move |next, _, cx| {
                    this.update(cx, |this, cx| this.save(Some(next), None, cx));
                })
        };

        let status_box = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .min_h(px(48.))
            .px(px(12.))
            .py(px(8.))
            .rounded(vrcx_0_native_kit::theme::radius_lg())
            .bg(p.alpha("muted", 40.))
            .child(icon(
                "heart-pulse",
                16.,
                if bpm.is_some() {
                    p.get("foreground")
                } else {
                    muted
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .when(bpm.is_none(), |el| el.text_color(muted))
                    .child(status_text),
            )
            .children(bpm.map(|bpm| {
                div()
                    .flex_none()
                    .flex()
                    .items_start()
                    .text_size(px(20.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(bpm.to_string())
                    .child(
                        div()
                            .ml(px(4.))
                            .mt(px(vrcx_0_native_kit::theme::baseline_margins(
                                &[(20., 20.), (text::XS, text::XS_LINE)],
                                cx,
                            )[1]))
                            .text_size(px(text::XS))
                            .line_height(px(text::XS_LINE))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(muted)
                            .child(t("view.tools.chatbox.heart_rate.bpm_unit", cx)),
                    )
            }));

        let open_button = {
            let this = this.clone();
            Button::new("chatbox-hr-parameters", "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("settings-2")
                .disabled(!send_parameters)
                .on_click(move |_, window, cx| {
                    this.update(cx, |this, cx| this.open_parameters(window, cx));
                })
        };
        let send_row = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .py(px(4.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap(px(2.))
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .child(t("view.tools.chatbox.heart_rate.send_parameters", cx))
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .line_height(px(text::XS_LINE))
                            .text_color(muted)
                            .child(t("view.tools.chatbox.heart_rate.send_parameters_hint", cx)),
                    ),
            )
            .child(hint_tooltip(
                "chatbox-hr-parameters-tip",
                open_button,
                t("view.tools.chatbox.heart_rate.parameters.open", cx),
            ))
            .child({
                let this = this.clone();
                Switch::new("chatbox-hr-send-parameters", send_parameters)
                    .disabled(self.pending)
                    .on_change(move |next, _, cx| {
                        this.update(cx, |this, cx| this.save(None, Some(next), cx));
                    })
            });

        let notes = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .pt(px(10.))
            .border_t_1()
            .border_color(p.get("stroke-subtle"))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .text_color(muted)
            .child(t("view.tools.chatbox.heart_rate.devices", cx))
            .child(t_with(
                "view.tools.chatbox.heart_rate.hint",
                &[("variable", "{heartrate}".to_string())],
                cx,
            ));

        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(status_box)
            .child(send_row)
            .child(notes);

        let open = self.open.unwrap_or(active);
        let toggle_card = this;
        settings_card(
            SettingsCardSpec {
                id: "chatbox-heart-rate",
                open,
                title: t("view.tools.chatbox.heart_rate.title", cx),
                description: t(
                    if active {
                        "view.tools.chatbox.module_on"
                    } else {
                        "view.tools.chatbox.module_off"
                    },
                    cx,
                ),
                action: Some(connect.into_any_element()),
                on_toggle: Rc::new(move |open, _, cx| {
                    toggle_card.update(cx, |this, cx| {
                        this.open = Some(open);
                        cx.notify();
                    })
                }),
            },
            body,
            cx,
        )
    }
}

/// `ChatboxHeartRateParametersDialog`'s body.
pub struct ParametersDialog {
    session: Entity<Session>,
    /// Value, beat, connected and percent, in that order.
    slots: [Synced; 4],
    defaults: Option<HeartRateParameters>,
    /// What `appHeartRateParametersGet` answered, applied on the next render.
    incoming: Option<HeartRateParametersEditor>,
    pub loaded: bool,
    pub saving: bool,
}

const SLOTS: [&str; 4] = ["value", "beat", "connected", "percent"];

impl ParametersDialog {
    fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let slots = [(); 4].map(|_| Synced::new("", "", window, cx));
        let mut dialog = Self {
            session,
            slots,
            defaults: None,
            incoming: None,
            loaded: false,
            saving: false,
        };
        dialog.load(cx);
        dialog
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let value = backend
                .call(|h| serde_json::to_value(h.heart_rate().parameters_editor()).ok())
                .await
                .flatten();
            let Some(editor) = value
                .and_then(|value| serde_json::from_value::<HeartRateParametersEditor>(value).ok())
            else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.incoming = Some(editor);
                cx.notify();
            });
        })
        .detach();
    }

    fn names(parameters: &HeartRateParameters) -> [String; 4] {
        [
            to_draft(&parameters.value),
            to_draft(&parameters.beat),
            to_draft(&parameters.connected),
            to_draft(&parameters.percent),
        ]
    }

    fn apply(
        &mut self,
        parameters: &HeartRateParameters,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (slot, draft) in self.slots.iter().zip(Self::names(parameters)) {
            slot.set(&draft, window, cx);
        }
    }

    /// The Reset button: the defaults back in the fields.
    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(defaults) = self.defaults.clone() {
            self.apply(&defaults, window, cx);
        }
    }

    /// `save`: `appHeartRateParametersSet`, then close.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let [value, beat, connected, percent] =
            [0, 1, 2, 3].map(|i| to_names(&self.slots[i].text(cx)));
        let parameters = HeartRateParameters {
            value,
            beat,
            connected,
            percent,
        };
        let Ok(json) = serde_json::to_value(&parameters) else {
            return;
        };
        self.saving = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let saved = backend
                .call(move |h| {
                    let parameters = serde_json::from_value(json).ok()?;
                    h.heart_rate().set_parameters(parameters).ok().map(|_| ())
                })
                .await
                .flatten()
                .is_some();
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                cx.notify();
                if saved {
                    host::close(DIALOG_ID, window, cx);
                } else {
                    toast(
                        ToastKind::Error,
                        t("view.tools.chatbox.heart_rate.parameters.save_failed", cx),
                        cx,
                    );
                }
            });
        })
        .detach();
    }
}

impl Render for ParametersDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(editor) = self.incoming.take() {
            self.apply(&editor.parameters, window, cx);
            self.defaults = Some(editor.defaults);
            self.loaded = true;
        }
        let muted = theme(cx).palette().get("muted-foreground");
        let mut list = div().flex().flex_col().gap(px(12.));
        for (slot, name) in self.slots.iter().zip(SLOTS) {
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .child(t(
                                &format!("view.tools.chatbox.heart_rate.parameters.{name}"),
                                cx,
                            )),
                    )
                    .child(TextInput::new(&slot.input))
                    .child(
                        div()
                            .text_size(px(text::XS))
                            .line_height(px(text::XS_LINE))
                            .text_color(muted)
                            .child(t(
                                &format!("view.tools.chatbox.heart_rate.parameters.{name}_hint"),
                                cx,
                            )),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("view.tools.chatbox.heart_rate.parameters.title", cx),
                t("view.tools.chatbox.heart_rate.parameters.description", cx),
                cx,
            ))
            .child(
                list.child(
                    div()
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .text_color(muted)
                        .child(t("view.tools.chatbox.heart_rate.parameters.vrcosc", cx)),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(
        phase: HeartRatePhase,
        bpm: Option<u16>,
        problem: Option<HeartRateProblem>,
    ) -> HeartRateStatus {
        HeartRateStatus {
            enabled: false,
            phase,
            device_name: None,
            bpm,
            problem,
            send_parameters: true,
        }
    }

    #[test]
    fn the_status_line_follows_the_phase() {
        let key = |s: &HeartRateStatus| status_text_key(Some(s));
        assert_eq!(
            key(&status(HeartRatePhase::Unavailable, None, None)),
            "view.tools.chatbox.heart_rate.unavailable"
        );
        assert_eq!(
            key(&status(HeartRatePhase::Waiting, None, None)),
            "view.tools.chatbox.heart_rate.waiting"
        );
        assert_eq!(
            key(&status(HeartRatePhase::Connected, Some(70), None)),
            "view.tools.chatbox.heart_rate.connected"
        );
        assert_eq!(
            key(&status(HeartRatePhase::Connected, None, None)),
            "view.tools.chatbox.heart_rate.no_reading"
        );
        assert_eq!(
            key(&status(HeartRatePhase::Connected, Some(0), None)),
            "view.tools.chatbox.heart_rate.no_reading"
        );
    }

    #[test]
    fn an_off_status_names_its_problem() {
        let off = |problem| status_text_key(Some(&status(HeartRatePhase::Off, None, problem)));
        assert_eq!(
            off(Some(HeartRateProblem::Incompatible)),
            "view.tools.chatbox.heart_rate.incompatible"
        );
        assert_eq!(
            off(Some(HeartRateProblem::PermissionDenied)),
            "view.tools.chatbox.heart_rate.permission_denied"
        );
        assert_eq!(off(None), "view.tools.chatbox.heart_rate.off");
        assert_eq!(status_text_key(None), "view.tools.chatbox.heart_rate.off");
    }

    #[test]
    fn drafts_join_and_split_names() {
        let names = vec!["a".to_string(), "b".to_string()];
        assert_eq!(to_draft(&names), "a, b");
        assert_eq!(to_names(" a , b,, "), names);
        assert!(to_names("  ").is_empty());
    }
}
