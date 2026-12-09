//! `AboutDialog.tsx` and `useAboutContributors.ts`: the About VRCX-0 card.
//! The wordmark, tagline, version and platform, the GitHub contributors wall
//! (fetched through the external API scope, six hours of staleness in the
//! web, here once per opening), the support links and the license line with
//! the button that opens the open source notices.

use std::collections::HashMap;

use gpui::{div, prelude::*, App, Context, Entity, FontWeight, SharedString, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{
    avatar_fallback, skeleton, AvatarSize, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::Tooltip;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::changelog_model::format_release_display_version;
use super::current_version;
use crate::dialogs::chrome::width;
use crate::dialogs::host;
use crate::session::Session;

const DIALOG: &str = "about";

/// `links.contributorsApi`.
const CONTRIBUTORS_API: &str =
    "https://api.github.com/repos/Map1en/VRCX-0/contributors?per_page=100";
/// `links.license`.
const LINK_LICENSE: &str = "https://github.com/Map1en/VRCX-0/blob/master/LICENSE";
/// `SUPPORT_LINKS`: key, label, href, icon.
const SUPPORT_LINKS: [(&str, &str, &str, &str); 3] = [
    (
        "github-sponsors",
        "GitHub Sponsors",
        "https://github.com/sponsors/Map1en",
        "heart",
    ),
    ("kofi", "Ko-fi", "https://ko-fi.com/map1en_", "coffee"),
    ("afdian", "爱发电", "https://ifdian.net/a/map1en_", "heart"),
];

/// `sm:max-w-[560px]`.
fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    width(560., viewport)
}

/// An `AboutContributor`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contributor {
    pub login: String,
    pub avatar_url: String,
    pub profile_url: String,
}

/// `isBotContributor`.
fn is_bot(entry: &Value) -> bool {
    let login = entry.get("login").and_then(Value::as_str).unwrap_or("");
    entry.get("type").and_then(Value::as_str) == Some("Bot")
        || login == "fossabot"
        || login.ends_with("[bot]")
}

/// `parseContributors`: the non-bot entries that have a login.
pub fn parse_contributors(data: &str) -> Result<Vec<Contributor>, String> {
    let parsed: Value = serde_json::from_str(data).map_err(|e| e.to_string())?;
    let Some(list) = parsed.as_array() else {
        return Err("GitHub contributors payload is not a list.".to_string());
    };
    let text_of = |entry: &Value, key: &str| {
        entry
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    Ok(list
        .iter()
        .filter(|e| e.is_object() && !is_bot(e))
        .map(|e| Contributor {
            login: text_of(e, "login"),
            avatar_url: text_of(e, "avatar_url"),
            profile_url: text_of(e, "html_url"),
        })
        .filter(|c| !c.login.is_empty())
        .collect())
}

/// `PLATFORM_LABELS` of the running host.
fn platform_label() -> &'static str {
    if cfg!(target_os = "windows") {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(target_os = "linux") {
        "Linux"
    } else {
        ""
    }
}

/// `getAppDisplayVersion`.
fn display_version() -> String {
    let version = current_version();
    let shown = format_release_display_version(&version);
    if shown.is_empty() {
        version
    } else {
        shown
    }
}

enum Contributors {
    Loading,
    Failed,
    Ready(Vec<Contributor>),
}

struct AboutDialog {
    contributors: Contributors,
}

/// Opens the dialog (the app menu's About item). The notices button closes it
/// and opens the open source notices.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|_| AboutDialog {
        contributors: Contributors::Loading,
    });
    let mut spec = host::DialogSpec::popover(dialog_width);
    spec.close_button = false;
    host::open(DIALOG, dialog.clone(), spec, window, cx);
    AboutDialog::load(&dialog, session, cx);
}

impl AboutDialog {
    fn load(this: &Entity<Self>, session: &Entity<Session>, cx: &mut App) {
        let Some(backend) = session.read(cx).backend.clone() else {
            return this.update(cx, |d, cx| {
                d.contributors = Contributors::Failed;
                cx.notify();
            });
        };
        let this = this.clone();
        cx.spawn(async move |cx| {
            let result = backend
                .call_async(move |h| async move {
                    let headers = HashMap::from([(
                        "Accept".to_string(),
                        "application/vnd.github+json".to_string(),
                    )]);
                    let response = h
                        .external_api()
                        .github_contributors(CONTRIBUTORS_API.to_string(), headers)
                        .await
                        .map_err(|e| e.to_string())?;
                    if response.status != 200 {
                        return Err(format!(
                            "GitHub contributors request failed ({}).",
                            response.status
                        ));
                    }
                    parse_contributors(&response.data)
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            cx.update(|cx| {
                this.update(cx, |d, cx| {
                    d.contributors = match result {
                        Ok(list) => Contributors::Ready(list),
                        Err(_) => Contributors::Failed,
                    };
                    cx.notify();
                })
            });
        })
        .detach();
    }
}

/// `ContributorNode`: a 44px round avatar, every second one 6px lower, the
/// login in a tooltip, a click opens the profile.
fn contributor_node(index: usize, contributor: &Contributor, cx: &App) -> gpui::AnyElement {
    let initials: String = contributor
        .login
        .chars()
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let url = contributor.profile_url.clone();
    let image = RemoteImage::new(contributor.avatar_url.clone())
        .size_hint(44.)
        .rounded(22.)
        .fallback(avatar_fallback(initials, AvatarSize::Lg, cx));
    let button = div()
        .id(SharedString::from(format!(
            "about-contributor-{}",
            contributor.login
        )))
        .size(px(44.))
        .rounded_full()
        .overflow_hidden()
        .cursor_pointer()
        .when(index % 2 == 1, |el| el.mt(px(6.)))
        .child(image)
        .on_click(move |_, _, cx| {
            if !url.is_empty() {
                cx.open_url(&url);
            }
        });
    Tooltip::new(
        SharedString::from(format!("about-contributor-tip-{}", contributor.login)),
        button,
        contributor.login.clone(),
    )
    .into_any_element()
}

/// `AboutContributorsWall`.
fn contributors_wall(state: &Contributors, cx: &App) -> gpui::AnyElement {
    let p = theme(cx).palette().clone();
    let wall = div()
        .flex()
        .flex_wrap()
        .items_start()
        .justify_center()
        .gap(px(8.))
        .min_h(px(44.))
        .w_full();
    match state {
        Contributors::Loading => wall
            .children((0..10).map(|i| {
                div().when(i % 2 == 1, |el| el.mt(px(6.))).child(skeleton(
                    SharedString::from(format!("about-skeleton-{i}")),
                    44.,
                    44.,
                    true,
                    cx,
                ))
            }))
            .into_any_element(),
        Contributors::Failed => wall
            .child(
                div()
                    .self_center()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(t("view.about.contributors_error", cx)),
            )
            .into_any_element(),
        Contributors::Ready(list) => wall
            .children(
                list.iter()
                    .enumerate()
                    .map(|(i, c)| contributor_node(i, c, cx)),
            )
            .into_any_element(),
    }
}

impl Render for AboutDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let platform = platform_label();
        // The host pads popovers by 16px; the web pads `px-7 pt-8 pb-6`.
        let ghost_link = |id: &'static str, label: SharedString| {
            Button::new(id, label)
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .geometry(28., 8., 4.)
                .text_color(p.alpha("muted-foreground", 70.))
                .hover_text_color(p.get("foreground"))
        };
        let license_link = ghost_link("about-license", t("view.about.license_line", cx))
            .on_click(|_, _, cx| cx.open_url(LINK_LICENSE));
        let licenses = ghost_link("about-licenses", t("app_menu.open_source_licenses", cx))
            .on_click(|_, window, cx| {
                host::close(DIALOG, window, cx);
                super::open_open_source_notice(window, cx);
            });

        div()
            .flex()
            .flex_col()
            .mx(px(12.))
            .mt(px(16.))
            .mb(px(8.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .text_center()
                    .child(
                        div()
                            .text_size(px(36.))
                            .line_height(px(36.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("VRCX-0"),
                    )
                    .child(
                        div()
                            .mt(px(12.))
                            .text_size(px(13.))
                            .text_color(p.get("muted-foreground"))
                            .child(t("view.about.tagline", cx)),
                    )
                    .child(
                        div()
                            .mt(px(12.))
                            .flex()
                            .h(px(24.))
                            .items_center()
                            .justify_center()
                            .gap(px(8.))
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.alpha("foreground", 80.))
                                    .child(display_version()),
                            )
                            .when(!platform.is_empty(), |el| {
                                el.child(
                                    div()
                                        .size(px(4.))
                                        .rounded_full()
                                        .bg(p.alpha("muted-foreground", 35.)),
                                )
                                .child(platform)
                            }),
                    ),
            )
            .child(
                div()
                    .mt(px(20.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(14.))
                    .text_center()
                    .child(
                        div()
                            .text_size(px(10.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.alpha("muted-foreground", 75.))
                            .child(t("view.about.contributors", cx).to_uppercase()),
                    )
                    .child(contributors_wall(&self.contributors, cx))
                    .child(
                        div()
                            .max_w(px(384.))
                            .text_size(px(text::XS))
                            .text_color(p.alpha("muted-foreground", 70.))
                            .child(t("view.about.thanks", cx)),
                    ),
            )
            .child(
                div()
                    .mt(px(24.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(10.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.alpha("muted-foreground", 60.))
                            .child(t("support_vrcx.title", cx).to_uppercase()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap(px(8.))
                            .children(SUPPORT_LINKS.iter().map(|(key, label, href, icon)| {
                                Button::new(
                                    SharedString::from(format!("about-support-{key}")),
                                    *label,
                                )
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::Sm)
                                .icon(*icon)
                                .text_color(p.get("muted-foreground"))
                                .on_click(move |_, _, cx| cx.open_url(href))
                            })),
                    ),
            )
            .child(
                div()
                    .mt(px(24.))
                    .pt(px(16.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(p.get("border"))
                    .child(license_link)
                    .child(licenses),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_contributors_drops_bots_and_empty_logins() {
        let data = r#"[
            {"login":"alice","avatar_url":"a.png","html_url":"https://github.com/alice","type":"User"},
            {"login":"dependabot[bot]","type":"Bot"},
            {"login":"fossabot","type":"User"},
            {"login":"","type":"User"},
            {"login":"bob","type":"User"},
            "junk"
        ]"#;
        let list = parse_contributors(data).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].login, "alice");
        assert_eq!(list[0].avatar_url, "a.png");
        assert_eq!(list[0].profile_url, "https://github.com/alice");
        assert_eq!(list[1].avatar_url, "");
    }

    #[test]
    fn parse_contributors_rejects_non_lists() {
        assert!(parse_contributors("{\"message\":\"x\"}").is_err());
        assert!(parse_contributors("not json").is_err());
    }
}
