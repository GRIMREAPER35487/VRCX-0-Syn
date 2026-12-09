//! `LoginPage` and its cards (`LoginFormCard`, `SavedAccountsCard`,
//! `LoginServerStatusAlert`, `LoginAccountExplainer`, `LoginPageFooter`).

use gpui::{
    div, prelude::*, AnyElement, Context, FontWeight, SharedString, Window, WindowControlArea,
};
use vrcx_0_native_kit::components::{
    alert, avatar_fallback, icon, spinner_sized, AlertVariant, AvatarSize, Button, ButtonSize,
    ButtonVariant, Checkbox,
};
use vrcx_0_native_kit::forms::{field, field_error, label};
use vrcx_0_native_kit::i18n::{current_locale, set_locale, t};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, DropdownMenu, MenuItem};
use vrcx_0_native_kit::panels::Toasts;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_xl, text, theme, Palette};

use super::qr::icon_alert;
use super::{auto_login, legacy, Account, Busy, LoginPage};
use crate::entity::actions::EntityActions;

/// `languageCodes` with each language's own name (`getLanguageName`).
const LANGUAGES: [(&str, &str); 11] = [
    ("cs", "\u{10c}e\u{161}tina"),
    ("de", "Deutsch"),
    ("en", "English"),
    ("es", "Espa\u{f1}ol"),
    ("fr", "Fran\u{e7}ais"),
    ("ja", "\u{65e5}\u{672c}\u{8a9e}"),
    ("ko", "\u{d55c}\u{ad6d}\u{c5b4}"),
    ("pt", "Portugu\u{ea}s"),
    ("ru", "\u{420}\u{443}\u{441}\u{441}\u{43a}\u{438}\u{439}"),
    ("zh-CN", "\u{7b80}\u{4f53}\u{4e2d}\u{6587}"),
    ("zh-TW", "\u{7e41}\u{9ad4}\u{4e2d}\u{6587}"),
];

/// The legacy migration button's label.
const LEGACY_MIGRATION_KEY: &str =
    "view.settings.advanced.advanced.database_cleanup.legacy_migration";

/// `links` (`shared/constants/link.ts`).
const LINK_GITHUB: &str = "https://github.com/Map1en/VRCX-0";
const LINK_DISCORD: &str = "https://discord.gg/fehKP3SVPN";
const LINK_STATUS: &str = "https://status.vrchat.com/";
const LINK_PASSWORD: &str = "https://vrchat.com/home/password";
const LINK_REGISTER: &str = "https://vrchat.com/register";

const EXPLAINER_KEYS: [&str; 4] = [
    "view.login.account_explainer.account_data",
    "view.login.account_explainer.password_destination",
    "view.login.account_explainer.local_storage",
    "view.login.account_explainer.open_source",
];

/// A bordered `bg-card` panel (`Card`).
pub(super) fn panel(p: &Palette) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(12.))
        .p(px(16.))
        .rounded(radius_xl())
        .border_1()
        .border_color(p.get("foreground/10"))
        .bg(p.get("card"))
        .text_color(p.get("card-foreground"))
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
}

fn window_button(
    id: &'static str,
    name: &str,
    size: f32,
    area: WindowControlArea,
    close: bool,
    p: &Palette,
) -> AnyElement {
    let rest = p.get("muted-foreground");
    let (hover_bg, hover_fg) = if close {
        (p.get("destructive"), p.get("destructive-foreground"))
    } else {
        (p.get("state-hover-surface"), p.get("foreground"))
    };
    div()
        .id(id)
        .group(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(36.))
        .h_full()
        .window_control_area(area)
        .hover(move |s| s.bg(hover_bg))
        .child(icon(name, size, rest).group_hover(id, move |s| s.text_color(hover_fg)))
        .into_any_element()
}

/// A text-only link button (`variant="link"`, `text-muted-foreground`).
fn link(id: &'static str, text: impl Into<SharedString>, p: &Palette) -> Button {
    Button::new(id, text)
        .variant(ButtonVariant::Link)
        .size(ButtonSize::Xs)
        .text_color(p.get("muted-foreground"))
}

impl LoginPage {
    /// The window frame: a drag area and the window buttons (the title bar
    /// of the shell without its menus).
    fn caption(&self, window: &Window, p: &Palette) -> AnyElement {
        let maximized = window.is_maximized();
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(32.))
            .bg(p.get("vrcx-0-titlebar-surface"))
            .child(
                div()
                    .id("login-drag")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h_full()
                    .items_center()
                    .child(window_button(
                        "login-min",
                        "minus",
                        16.,
                        WindowControlArea::Min,
                        false,
                        p,
                    ))
                    .child(window_button(
                        "login-max",
                        if maximized { "copy" } else { "square" },
                        12.,
                        WindowControlArea::Max,
                        false,
                        p,
                    ))
                    .child(window_button(
                        "login-close",
                        "x",
                        16.,
                        WindowControlArea::Close,
                        true,
                        p,
                    )),
            )
            .into_any_element()
    }

    /// `LoginPageHeader` (the title and the language) and
    /// `LoginPageUtilities` (the menu at its end).
    fn header(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let title = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(2.))
            .child(
                div()
                    .truncate()
                    .text_size(px(18.))
                    .line_height(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("VRCX-0"),
            )
            .child(
                div()
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(p.get("muted-foreground"))
                    .child(t("view.login.tagline", cx)),
            );
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(title)
                    .child(self.language_menu(cx)),
            )
            .child(self.utilities_menu(busy, cx))
            .into_any_element()
    }

    /// The language `Select` of `LoginPageHeader`: a muted globe trigger
    /// with the current language's own name.
    fn language_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let locale = current_locale(cx);
        let selected = LANGUAGES.iter().position(|(code, _)| *code == locale);
        let name = selected.map_or("English", |i| LANGUAGES[i].1);
        let session = self.session.clone();
        DropdownMenu::new(
            "login-language",
            Button::new("login-language-trigger", name)
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .icon("globe")
                .icon_end("chevron-down")
                .text_color(p.get("muted-foreground")),
        )
        .align(Align::End)
        .width(144.)
        .radio_group(
            LANGUAGES.iter().map(|(_, name)| *name),
            selected,
            move |index, _, cx| {
                let code = LANGUAGES[index].0;
                // `handleLanguageChange`: `cancelPendingAutoLogin`, then
                // `setAppLanguagePreference` (the kit's locale and the
                // `appLanguage` config).
                auto_login::cancel_pending(cx);
                set_locale(code, cx);
                session.update(cx, |s, cx| {
                    s.set_config_or(
                        vec![("appLanguage", code.to_string())],
                        "view.auth.toast.failed_to_change_language",
                        cx,
                    );
                    cx.notify();
                });
                cx.refresh_windows();
            },
        )
        .into_any_element()
    }

    /// `LoginPageUtilities`: the settings menu with the proxy dialog and the
    /// profile backup restore.
    fn utilities_menu(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let page = cx.entity();
        let restore_page = page.clone();
        DropdownMenu::new(
            "login-utilities",
            Button::new("login-more", "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("settings")
                .text_color(p.get("foreground")),
        )
        .align(Align::End)
        .fit()
        .entry(
            MenuItem::new(t("view.login.proxy_settings", cx))
                .icon("network")
                .on_select(move |window, cx| {
                    page.update(cx, |this, cx| this.open_proxy(window, cx))
                }),
        )
        .entry(
            MenuItem::new(t("profile_backup.restore_from_backup", cx))
                .icon("archive-restore")
                .disabled(busy)
                .on_select(move |window, cx| {
                    restore_page.update(cx, |this, cx| this.restore_profile_backup(window, cx))
                }),
        )
        .into_any_element()
    }

    /// `openProxyDialog`: the preferences load first when they are not
    /// there yet.
    fn open_proxy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        auto_login::cancel_pending(cx);
        let session = self.session.clone();
        let handle = window.window_handle();
        let open = session.clone();
        crate::session::Session::ensure_preferences(
            &session,
            "view.auth.toast.failed_to_load_proxy_settings",
            cx,
            move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    crate::dialogs::settings_proxy::open_with(
                        &open,
                        "view.auth.toast.failed_to_save_proxy_settings",
                        window,
                        cx,
                    )
                });
            },
        );
    }

    /// `restoreProfileBackup`: the profile backup dialog, whose restore
    /// button picks the backup and validates it.
    fn restore_profile_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auth_busy(cx) {
            return;
        }
        auto_login::cancel_pending(cx);
        crate::dialogs::tools::profile_backup::open(&self.session, window, cx);
    }

    /// The expired account's `Alert` (`view.login.expired_account`).
    fn expired_alert(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let account = self.prepared.as_ref().filter(|_| self.expired_account)?;
        let p = theme(cx).palette().clone();
        Some(icon_alert(
            "triangle-alert",
            Some(vrcx_0_native_kit::i18n::t_with(
                "view.login.expired_account.title",
                &[("name", account.name())],
                cx,
            )),
            t("view.login.expired_account.description", cx),
            &p,
        ))
    }

    /// `LoginServerStatusAlert`: shown while VRChat reports an issue.
    fn server_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (indicator, message) = {
            let s = self.session.read(cx);
            let message = if s.status.vrc_summary.is_empty() {
                s.status.vrc_status.clone()
            } else {
                s.status.vrc_summary.clone()
            };
            (s.vrc_indicator.clone(), message)
        };
        if indicator.is_empty() || indicator == "none" {
            return None;
        }
        let p = theme(cx).palette().clone();
        let variant = if matches!(indicator.as_str(), "major" | "critical") {
            AlertVariant::Destructive
        } else {
            AlertVariant::Default
        };
        Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(alert(
                    t("status_bar.servers_issue", cx),
                    message,
                    variant,
                    cx,
                ))
                .child(
                    Button::new("login-status-link", t("status_bar.view_status", cx))
                        .variant(ButtonVariant::Link)
                        .size(ButtonSize::Xs)
                        .icon_end("external-link")
                        .text_color(p.get("foreground"))
                        .on_click(|_, _, cx| cx.open_url(LINK_STATUS)),
                )
                .into_any_element(),
        )
    }

    /// One saved account row of `SavedAccountsCard`.
    fn account_row(
        &self,
        index: usize,
        account: &Account,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let relogging = matches!(&self.busy, Busy::Saved(id) if *id == account.id);
        let name = account.name();
        let initials: String = name
            .trim()
            .chars()
            .take(2)
            .collect::<String>()
            .to_uppercase();
        let initials = if initials.is_empty() {
            "?".into()
        } else {
            initials
        };
        let subtitle = if account.username.is_empty() {
            account.id.clone()
        } else {
            account.username.clone()
        };
        let avatar = div()
            .relative()
            .flex_none()
            .size(px(40.))
            .rounded_full()
            .overflow_hidden()
            .child(avatar_fallback(initials, AvatarSize::Lg, cx))
            .when(!account.icon_url.is_empty(), |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded_full()
                        .bg(p.get("muted"))
                        .child(
                            RemoteImage::new(account.icon_url.clone())
                                .size_hint(40.)
                                .rounded(20.),
                        ),
                )
            });
        let login = account.clone();
        let remove = account.clone();
        let row =
            div()
                .id(("login-account", index))
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(12.))
                .p(px(8.))
                .rounded(px(8.))
                .bg(p.alpha("muted", 40.))
                .when(!busy, |el| {
                    el.cursor_pointer()
                        .hover(|s| s.bg(p.get("muted")))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.login_saved(&login, window, cx)
                        }))
                })
                .when(busy && !relogging, |el| el.opacity(0.5))
                .child(avatar)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(text::XS))
                                .line_height(px(text::XS_LINE))
                                .text_color(p.get("muted-foreground"))
                                .child(subtitle),
                        ),
                )
                .when(relogging, |el| {
                    el.child(spinner_sized(
                        ("login-account-spin", index),
                        16.,
                        p.get("muted-foreground"),
                    ))
                })
                .when(!account.has_login_credentials, |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(4.))
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .child(icon("log-in", 14., p.get("muted-foreground")))
                            .child(t("view.login.saved_group.requires_login", cx)),
                    )
                });
        let remove_label = vrcx_0_native_kit::i18n::t_with(
            "view.login.saved_account_remove.description",
            &[("name", name)],
            cx,
        );
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(row)
            .child(hint_tooltip(
                ("login-account-remove-tip", index),
                Button::new(("login-account-remove", index), "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("trash-2")
                    .disabled(busy)
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.ask_remove(&remove, window, cx)
                        }),
                    ),
                remove_label,
            ))
            .into_any_element()
    }

    fn group_label(&self, title: SharedString, hint: SharedString, p: &Palette) -> AnyElement {
        div()
            .flex()
            .items_baseline()
            .justify_between()
            .gap(px(8.))
            .px(px(8.))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.alpha("foreground", 80.))
                    .child(title),
            )
            .child(div().text_color(p.get("muted-foreground")).child(hint))
            .into_any_element()
    }

    /// `SavedAccountsCard`.
    fn saved_accounts_card(
        &self,
        busy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let with_password: Vec<usize> = (0..self.accounts.len())
            .filter(|&i| self.accounts[i].has_login_credentials)
            .collect();
        let without_password: Vec<usize> = (0..self.accounts.len())
            .filter(|&i| !self.accounts[i].has_login_credentials)
            .collect();
        let mixed = !with_password.is_empty() && !without_password.is_empty();
        let mut list = div()
            .id("login-accounts")
            .flex()
            .flex_col()
            .gap(px(8.))
            .max_h(px(380.))
            .smooth_scroll_y(window, cx)
            .p(px(4.));
        if mixed {
            list = list.child(self.group_label(
                t("view.login.saved_group.with_password", cx),
                t("view.login.saved_group.with_password_hint", cx),
                &p,
            ));
        }
        for i in with_password {
            list = list.child(self.account_row(i, &self.accounts[i], busy, cx));
        }
        if !without_password.is_empty() {
            if mixed {
                list = list.child(div().h(px(1.)).mx(px(8.)).my(px(4.)).bg(p.get("border")));
            }
            list = list.child(self.group_label(
                t("view.login.saved_group.without_password", cx),
                t("view.login.saved_group.without_password_hint", cx),
                &p,
            ));
            for i in without_password {
                list = list.child(self.account_row(i, &self.accounts[i], busy, cx));
            }
        }
        panel(&p)
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(22.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_center()
                    .child(t("view.login.savedAccounts", cx)),
            )
            .child(list)
            .child(
                div().flex().flex_col().child(
                    Button::new("login-other-account", t("view.login.useOtherAccount", cx))
                        .variant(ButtonVariant::Secondary)
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.use_other_account(None, window, cx)
                        })),
                ),
            )
            .into_any_element()
    }

    /// `LoginFormCard`.
    fn form_card(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let submitting = self.busy == Busy::Submitting;
        let username_invalid = !self.username_error.is_empty();
        let password_invalid = !self.password_error.is_empty();
        let back = self.has_saved_accounts().then(|| {
            Button::new("login-back", t("view.login.backToSavedAccounts", cx))
                .variant(ButtonVariant::Link)
                .size(ButtonSize::Xs)
                .icon("arrow-left")
                .text_color(p.get("muted-foreground"))
                .on_click(cx.listener(|this, _, _, cx| this.back_to_saved(cx)))
        });
        // An expired account is shown by the page's alert instead.
        let prepared = self
            .prepared
            .as_ref()
            .filter(|_| !self.expired_account)
            .map(|account| {
                let name = account.name();
                let initials: String = name
                    .trim()
                    .chars()
                    .take(2)
                    .collect::<String>()
                    .to_uppercase();
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.alpha("muted", 40.))
                    .child(avatar_fallback(
                        if initials.is_empty() {
                            "?".to_string()
                        } else {
                            initials
                        },
                        AvatarSize::Default,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(div().truncate().font_weight(FontWeight::MEDIUM).child(name))
                            .child(
                                div()
                                    .text_size(px(text::XS))
                                    .line_height(px(text::XS_LINE))
                                    .text_color(p.get("muted-foreground"))
                                    .child(t("view.login.passwordless_account_hint", cx)),
                            ),
                    )
            });
        let save = self.save_credentials;
        panel(&p)
            .children(back)
            .children(prepared)
            .child(
                field()
                    .child(label(t("view.login.field.username", cx), cx))
                    .child(
                        TextInput::new(&self.username)
                            .disabled(busy)
                            .invalid(username_invalid),
                    )
                    .children(
                        username_invalid.then(|| field_error(self.username_error.clone(), cx)),
                    ),
            )
            .child(
                field()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(label(t("view.login.field.password", cx), cx))
                            .child(
                                link("login-forgot", t("view.login.forgotPassword", cx), &p)
                                    .on_click(|_, _, cx| cx.open_url(LINK_PASSWORD)),
                            ),
                    )
                    .child(
                        TextInput::new(&self.password)
                            .disabled(busy)
                            .invalid(password_invalid),
                    )
                    .children(
                        password_invalid.then(|| field_error(self.password_error.clone(), cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(Checkbox::new("login-save", save).disabled(busy).on_change({
                        let page = cx.entity().downgrade();
                        move |checked, _, cx| {
                            auto_login::cancel_pending(cx);
                            let _ = page.update(cx, |this, cx| {
                                this.save_credentials = checked;
                                cx.notify();
                            });
                        }
                    }))
                    .child(label(t("view.login.field.saveCredentials", cx), cx))
                    .child(hint_tooltip(
                        "login-save-tip",
                        icon("info", 14., p.get("muted-foreground")),
                        t("view.login.field.saveCredentialsHint", cx),
                    )),
            )
            .child(
                div().flex().flex_col().child(
                    Button::new(
                        "login-submit",
                        if submitting {
                            t("view.login.signingIn", cx)
                        } else {
                            t("view.login.login", cx)
                        },
                    )
                    .size(ButtonSize::Lg)
                    .loading(submitting)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                ),
            )
            .child(
                // `view.login.or` between rules.
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(p.get("muted-foreground"))
                    .child(div().flex_1().h(px(1.)).bg(p.get("border")))
                    .child(t("view.login.or", cx))
                    .child(div().flex_1().h(px(1.)).bg(p.get("border"))),
            )
            .child(
                div().flex().flex_col().child(
                    Button::new("login-qr", t("view.login.qr.button", cx))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Lg)
                        .icon("qr-code")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.start_qr(window, cx))),
                ),
            )
            .child(
                div().flex().justify_center().child(
                    link("login-register", t("view.login.register", cx), &p)
                        .on_click(|_, _, cx| cx.open_url(LINK_REGISTER)),
                ),
            )
            .into_any_element()
    }

    /// A card with a spinner and a line of text (auto-login, finishing).
    fn waiting_card(&self, message: SharedString, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        panel(&p)
            .items_center()
            .gap(px(12.))
            .py(px(32.))
            .child(spinner_sized("login-wait", 20., p.get("muted-foreground")))
            .child(
                div()
                    .text_center()
                    .text_color(p.get("muted-foreground"))
                    .child(message),
            )
            .into_any_element()
    }

    /// `LoginAccountExplainer`.
    fn explainer(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let open = self.explainer_open;
        let list = open.then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .w_full()
                .px(px(12.))
                .py(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_color(p.get("border"))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .text_color(p.get("muted-foreground"))
                .children(
                    EXPLAINER_KEYS
                        .iter()
                        .map(|key| div().child(format!("\u{2022} {}", t(key, cx)))),
                )
        });
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .child(
                Button::new(
                    "login-explainer",
                    t("view.login.account_explainer.title", cx),
                )
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Xs)
                .icon_end(if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                })
                .text_color(p.get("muted-foreground"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.explainer_open = !this.explainer_open;
                    cx.notify();
                })),
            )
            .children(list)
            .into_any_element()
    }

    /// The "Migrate VRCX Data" button under the cards.
    fn migrate_button(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        div()
            .flex()
            .justify_center()
            .child(
                Button::new("login-legacy-migration", t(LEGACY_MIGRATION_KEY, cx))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .icon("database")
                    .text_color(p.get("muted-foreground"))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        // `migrateLegacyVrcxData`.
                        auto_login::cancel_pending(cx);
                        legacy::prompt(this.session.clone(), window, cx);
                    })),
            )
            .into_any_element()
    }

    /// `LoginPageFooter`.
    fn footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .py(px(8.))
            .text_size(px(text::XS))
            .text_color(p.get("muted-foreground"))
            .child(t("view.login.unofficial", cx))
            .child(link("login-github", "GitHub", &p).on_click(|_, _, cx| cx.open_url(LINK_GITHUB)))
            .child(
                link("login-discord", "Discord", &p).on_click(|_, _, cx| cx.open_url(LINK_DISCORD)),
            )
            .into_any_element()
    }
}

impl Render for LoginPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let busy = self.auth_busy(cx);
        // What the startup auto-login left for the page is taken outside
        // this frame.
        if auto_login::handoff_pending(cx) {
            cx.defer_in(window, |this, window, cx| this.consume_handoff(window, cx));
        }
        let signing_in = self.session.read(cx).auto_login;
        let toaster = cx
            .try_global::<EntityActions>()
            .and_then(|a| a.toaster.clone());

        let failure = self.failure.clone().map(|message| {
            alert(
                t("view.auth.toast.failed_to_authenticate", cx),
                message,
                AlertVariant::Destructive,
                cx,
            )
        });
        let qr_shown = self.qr_shown();
        let body: AnyElement = if signing_in {
            self.waiting_card(t("view.login.signingIn", cx), cx)
        } else if let Some(card) = self.challenge_card(cx) {
            card
        } else if self.busy == Busy::Finishing {
            self.waiting_card(t("view.login.signingIn", cx), cx)
        } else if qr_shown {
            self.qr_card(cx)
        } else if self.has_saved_accounts() && !self.manual {
            self.saved_accounts_card(busy, window, cx)
        } else {
            self.form_card(busy, cx)
        };
        let form_shown = !signing_in
            && self.challenge.is_none()
            && self.busy != Busy::Finishing
            && !qr_shown
            && !(self.has_saved_accounts() && !self.manual);
        let explainer = form_shown.then(|| self.explainer(cx));
        let expired = self.expired_alert(cx);
        let migrate = self.migrate_button(busy, cx);
        let header = self.header(busy, cx);
        let status = self.server_status(cx);
        let footer = self.footer(cx);

        div()
            .id("login-page")
            .size_full()
            .flex()
            .flex_col()
            .font(vrcx_0_native_kit::theme::app_font(cx))
            .bg(p.get("vrcx-0-app-surface"))
            .text_color(p.get("foreground"))
            .child(self.caption(window, &p))
            .child(
                div()
                    .id("login-body")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .smooth_scroll_y(window, cx)
                    .items_center()
                    .py(px(24.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w_full()
                            .max_w(px(512.))
                            .my_auto()
                            .px(px(24.))
                            .gap(px(16.))
                            .child(header)
                            .children(status)
                            .children(expired)
                            .children(failure)
                            .child(body)
                            .children(explainer)
                            .child(migrate),
                    ),
            )
            .child(footer)
            .children(crate::dialogs::host::host(window, cx))
            .children(crate::entity::modal::modal_host(window, cx))
            .children(toaster.map(|t| Toasts::new(&t)))
    }
}
