//! `LaunchProfileOption.tsx`: the collapsible "Launch profile" row of the
//! launch dialog. A text field for the profile number (Base UI's
//! `Autocomplete`: the earlier profiles drop down on a press, nothing is
//! filtered) and an info tooltip.

use gpui::{
    anchored, deferred, div, prelude::*, AnyElement, App, ElementId, Entity, MouseButton,
    SharedString, Window,
};
use gpui_component::input::InputState;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::overlay::Tooltip;
use vrcx_0_native_kit::panels::Collapsible;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::model::{parse_launch_profile, LaunchProfileSettings, LaunchProfileSettingsByAccount};
use super::LaunchDialog;

/// The state the row keeps on the dialog.
pub(super) struct ProfileOption {
    /// `profileSettings`: every account's saved option.
    pub settings: LaunchProfileSettingsByAccount,
    /// `profileAccount` (`currentUserId ?? ''`) the settings were last read
    /// for; `None` until they are loaded.
    pub account: Option<String>,
    /// `profileOpen`: `profileSettings[profileAccount]?.open ?? false`.
    pub open: bool,
    /// `profileHistory`: `profileSettings[profileAccount]?.history ?? []`.
    pub history: Vec<String>,
    /// `profileInput`.
    pub input: Entity<InputState>,
    /// The drop-down of earlier profiles.
    pub list_open: bool,
    pub highlighted: Option<usize>,
}

impl ProfileOption {
    pub fn new(input: Entity<InputState>) -> Self {
        Self {
            settings: LaunchProfileSettingsByAccount::new(),
            account: None,
            open: false,
            history: Vec::new(),
            input,
            list_open: false,
            highlighted: None,
        }
    }

    /// Points `open` and `history` at `account`'s saved option.
    pub fn select_account(&mut self, account: &str) {
        let current = self.settings.get(account).cloned().unwrap_or_default();
        self.account = Some(account.to_string());
        self.open = current.open;
        self.history = current.history;
    }

    /// `saveProfileSettings`: stores `next` for the current account and
    /// returns the whole map as `setObject` writes it.
    pub fn save(&mut self, next: LaunchProfileSettings) -> String {
        let account = self.account.clone().unwrap_or_default();
        self.open = next.open;
        self.history = next.history.clone();
        self.settings.insert(account.clone(), next);
        self.account = Some(account);
        serde_json::to_string(&self.settings).unwrap_or_else(|_| "{}".into())
    }

    /// `launchProfile`: the chosen profile while the option is open.
    pub fn launch_profile(&self, cx: &App) -> Option<u64> {
        if !self.open {
            return None;
        }
        parse_launch_profile(self.input.read(cx).value().as_ref())
    }

    /// `profileInvalid`.
    pub fn invalid(&self, cx: &App) -> bool {
        self.open && self.launch_profile(cx).is_none()
    }
}

/// The collapsible's trigger: a ghost `sm` button, `text-muted-foreground`,
/// with the chevron turned down while open.
pub(super) fn toggle_button(
    id: &'static str,
    label: SharedString,
    open: bool,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let p = theme(cx).palette().clone();
    div().flex().child(
        Button::new(id, label)
            .icon(if open {
                "chevron-down"
            } else {
                "chevron-right"
            })
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .text_color(p.get("muted-foreground"))
            .on_click(move |_, window, cx| on_toggle(window, cx)),
    )
}

/// The info icon and its tooltip (`TooltipContent className="max-w-64"`).
pub(super) fn info_hint(id: &'static str, text: SharedString, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    Tooltip::new(
        id,
        div()
            .flex()
            .flex_none()
            .items_center()
            .child(icon("info", 14., p.get("muted-foreground"))),
        text,
    )
    .max_width(Some(256.))
    .into_any_element()
}

/// `LaunchProfileOption`.
pub(super) fn render(
    dialog: &Entity<LaunchDialog>,
    option: &ProfileOption,
    disabled: bool,
    field_width: f32,
    cx: &mut App,
) -> AnyElement {
    let dp = theme(cx).dark_palette().clone();
    let open = option.open;
    let invalid = option.invalid(cx);

    let toggle_dialog = dialog.clone();
    let trigger = toggle_button(
        "launch-profile-toggle",
        t("dialog.launch.profile.toggle", cx),
        open,
        move |_, cx| {
            toggle_dialog.update(cx, |d, cx| d.set_profile_open(!d.profile.open, cx));
        },
        cx,
    );

    let field = TextInput::new(&option.input)
        .disabled(disabled)
        .invalid(invalid);
    let press_dialog = dialog.clone();
    let outside_dialog = dialog.clone();
    let history = option.history.clone();
    let highlighted = option.highlighted;
    let popup = (option.list_open && !history.is_empty() && !disabled).then(|| {
        let rows: Vec<AnyElement> = history
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let pick_dialog = dialog.clone();
                let hover_dialog = dialog.clone();
                let value = entry.clone();
                div()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .id(ElementId::from(SharedString::from(format!(
                        "launch-profile-entry-{index}"
                    ))))
                    .flex()
                    .w_full()
                    .items_center()
                    .px(px(6.))
                    .py(px(4.))
                    .rounded(radius_md())
                    .cursor_pointer()
                    .text_color(dp.get("popover-foreground"))
                    .when(highlighted == Some(index), |el| {
                        el.bg(dp.get("accent"))
                            .text_color(dp.get("accent-foreground"))
                    })
                    .child(entry.clone())
                    .on_hover(move |hovered, _, cx| {
                        if *hovered {
                            hover_dialog.update(cx, |d, cx| {
                                d.profile.highlighted = Some(index);
                                cx.notify();
                            });
                        }
                    })
                    .on_click(move |_, window, cx| {
                        let value = value.clone();
                        pick_dialog.update(cx, |d, cx| d.pick_profile(&value, window, cx));
                    })
                    .into_any_element()
            })
            .collect();
        div().absolute().top_full().left_0().child(
            deferred(
                anchored().child(
                    div()
                        .id("launch-profile-popup")
                        .occlude()
                        .mt(px(6.))
                        .w(px(field_width))
                        .flex()
                        .flex_col()
                        .p(px(4.))
                        .rounded(radius_lg())
                        .bg(dp.get("popover"))
                        .text_color(dp.get("popover-foreground"))
                        .shadow(vrcx_0_native_kit::overlay::ring_shadow_md(&dp, true))
                        .on_mouse_down_out(move |_, _, cx| {
                            outside_dialog.update(cx, |d, cx| {
                                d.profile.list_open = false;
                                cx.notify();
                            });
                        })
                        .children(rows),
                ),
            )
            .with_priority(1),
        )
    });

    let content = div()
        .mx(px(-4.))
        .mb(px(-4.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .p(px(4.))
                .child(
                    div()
                        .id("launch-profile-field")
                        .relative()
                        .min_w_0()
                        .flex_1()
                        // `openOnInputClick`.
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            press_dialog.update(cx, |d, cx| {
                                if !d.profile.list_open {
                                    d.profile.list_open = true;
                                    d.profile.highlighted = None;
                                    cx.notify();
                                }
                            });
                        })
                        .child(field)
                        .children(popup),
                )
                .child(info_hint(
                    "launch-profile-hint",
                    t("dialog.launch.profile.hint", cx),
                    cx,
                )),
        )
        .into_any_element();

    Collapsible::new("launch-profile", open)
        .mt(px(-8.))
        .trigger(trigger)
        .content(content)
        .into_any_element()
}
