//! `InviteRulesTab.tsx`: the invite request auto-reply settings.

use gpui::{div, prelude::*, AnyElement, Context, Window};
use vrcx_0_native_kit::components::{icon, Switch};
use vrcx_0_native_kit::forms::label;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::model::{self, I18N_ROOT, STATUS_OPTIONS};
use super::widgets::{card, choice_select, field_block, hint};
use super::{shared, PresenceDialog};

impl PresenceDialog {
    /// `PresenceInviteRequestsDialog`'s body: `InviteRulesTab`.
    pub(super) fn invite_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let loading = self.loading;
        let enabled = self.invite.requests != "Off";
        let selected_only = self.invite.requests == "Selected Favorites";
        let section_disabled = loading || !enabled;
        if let Some(picker) = self.picker.clone() {
            if self.picker_disabled != Some(section_disabled) {
                self.picker_disabled = Some(section_disabled);
                picker.update(cx, |p, cx| p.set_disabled(section_disabled, cx));
            }
        }
        let muted = theme(cx).palette().get("muted-foreground");

        // Auto-reply switch.
        let current = self.invite.requests.clone();
        let switch_changed = Self::changed(&this, move |d, checked: bool, _, cx| {
            let value = if checked {
                model::normalize_auto_accept_mode(&current)
            } else {
                "Off"
            };
            d.save_invite("autoAcceptInviteRequests", value.to_string(), cx)
        });
        let header = card(cx).p(px(12.)).child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(label(
                            t(
                                &format!("{I18N_ROOT}.auto_send_invites_for_request_invite"),
                                cx,
                            ),
                            cx,
                        ))
                        .child(hint(
                            t(&format!("{I18N_ROOT}.auto_send_invites_description"), cx),
                            cx,
                        )),
                )
                .child(
                    Switch::new("presence-invite-enabled", enabled)
                        .disabled(loading)
                        .on_change(move |value, window, cx| switch_changed(value, window, cx)),
                ),
        );

        // Allowlist.
        let mode_ix = usize::from(selected_only);
        let mode_labels = shared([
            t(&format!("{I18N_ROOT}.all_favorite_friends"), cx),
            t(&format!("{I18N_ROOT}.selected_favorite_groups"), cx),
        ]);
        let mode = choice_select(
            "presence-invite-mode",
            mode_labels,
            mode_ix,
            320.,
            section_disabled,
            Self::changed(&this, |d, ix: usize, _, cx| {
                let value = if ix == 1 {
                    "Selected Favorites"
                } else {
                    "All Favorites"
                };
                d.save_invite("autoAcceptInviteRequests", value.to_string(), cx)
            }),
        );
        let group_options = self.friend_group_options(cx);
        let groups = self.check_list(
            "invite-groups",
            self.invite.groups.clone(),
            group_options,
            Self::changed(&this, |d, next: Vec<String>, _, cx| {
                d.save_invite_list("autoAcceptInviteGroups", next, cx)
            }),
            window,
            cx,
        );
        let status_options: Vec<model::Choice> = STATUS_OPTIONS
            .iter()
            .map(|s| {
                let name = model::status_label_key(s)
                    .map(|k| t(k, cx).to_string())
                    .unwrap_or_else(|| (*s).to_string());
                ((*s).to_string(), name)
            })
            .collect();
        let statuses = self.check_list(
            "invite-statuses",
            self.invite.statuses.clone(),
            status_options,
            Self::changed(&this, |d, next: Vec<String>, _, cx| {
                d.save_invite_list("autoAcceptInviteStatuses", next, cx)
            }),
            window,
            cx,
        );
        let allowlist = card(cx)
            .p(px(12.))
            .gap(px(8.))
            .when(section_disabled, |el| el.opacity(0.75))
            .child(label(t(&format!("{I18N_ROOT}.allowlist_mode"), cx), cx))
            .child(hint(
                t(&format!("{I18N_ROOT}.allowlist_mode_description"), cx),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(field_block(
                        t(&format!("{I18N_ROOT}.allowlist_mode"), cx),
                        mode,
                        cx,
                    ))
                    .child(
                        field_block(
                            t(&format!("{I18N_ROOT}.selected_favorite_groups_label"), cx),
                            groups,
                            cx,
                        )
                        .when(!selected_only, |el| el.opacity(0.5)),
                    )
                    .child(
                        field_block(
                            t(&format!("{I18N_ROOT}.allowed_statuses_label"), cx),
                            statuses,
                            cx,
                        )
                        .child(hint(
                            t(&format!("{I18N_ROOT}.allowed_statuses_description"), cx),
                            cx,
                        )),
                    ),
            );

        // Invite message.
        let message = card(cx)
            .p(px(12.))
            .when(section_disabled, |el| el.opacity(0.5))
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(label(t(&format!("{I18N_ROOT}.invite_message"), cx), cx))
                            .child(hint(
                                t(&format!("{I18N_ROOT}.invite_message_description"), cx),
                                cx,
                            )),
                    )
                    .children(self.picker.clone()),
            );

        // `Alert`.
        let p = theme(cx).palette().clone();
        let note = div()
            .flex()
            .items_start()
            .gap(px(10.))
            .rounded(vrcx_0_native_kit::theme::radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .px(px(12.))
            .py(px(10.))
            .child(div().flex_none().mt(px(2.)).child(icon("info", 16., muted)))
            .child(
                div()
                    .text_size(px(text::SM))
                    .text_color(muted)
                    .child(t(&format!("{I18N_ROOT}.automatic_replies_note"), cx)),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header)
            .child(allowlist)
            .child(message)
            .child(note)
            .into_any_element()
    }
}
