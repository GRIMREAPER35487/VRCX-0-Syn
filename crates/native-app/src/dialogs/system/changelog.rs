//! `ChangelogDialog.tsx` and `PostUpdateChangelogToastHost.tsx`: the
//! release notes of the last ten releases of the build's channel, read from
//! GitHub (`fetchChangelogReleases`), a version list on the left, the notes
//! of the chosen version on the right, a language picker, and the support
//! links. After an update a toast (or the dialog itself, per the setting)
//! offers the notes of the new version.
//!
//! Unlike the web, which keeps every version in one scrolling column and
//! tracks the one in view, the version list here picks the version shown.

use std::collections::HashMap;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Window};
use gpui_component::text::TextView;
use serde_json::Value;
use vrcx_0_native_kit::components::{
    icon, spinner_sized, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::dates::{format_date_filter, DateFilter};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions, ToastPosition};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::changelog_model::{
    build_changelog_sections, changelog_channel, changelog_fetch_done, find_changelog_release,
    format_release_display_version, normalize_release_list, resolve_post_update_state,
    resolve_preferred_changelog_language, soft_breaks_to_hard, ChangelogSection, PostUpdateState,
    Release, CHANGELOG_MAX_PAGES, CHANGELOG_RELEASE_LIMIT, GITHUB_RELEASES_PER_PAGE,
    GITHUB_RELEASES_URL,
};
use super::{current_version, toaster};
use crate::dialogs::chrome::{band, width_5xl};
use crate::dialogs::host;
use crate::entity::text::date_prefs;
use crate::session::Session;

const DIALOG: &str = "changelog";
pub const LINK_RELEASES: &str = "https://github.com/Map1en/VRCX-0/releases";
pub const LINK_GITHUB: &str = "https://github.com/Map1en/VRCX-0";
pub const LINK_SPONSORS: &str = "https://github.com/sponsors/Map1en";

/// `POST_UPDATE_CHANGELOG_TOAST_CONFIG_KEY` and the two version keys.
const TOAST_CONFIG_KEY: &str = "VRCX_showPostUpdateChangelogToast";
const SEEN_VERSION_CONFIG_KEY: &str = "VRCX_seenPostUpdateChangelogVersion";
const LAST_STARTED_VERSION_CONFIG_KEY: &str = "VRCX_lastStartedVersion";

/// `h-[min(85vh,820px)]`.
fn dialog_height(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    (f32::from(viewport.height) * 0.85).min(820.)
}

/// Opens the dialog (`setChangelogTargetVersion(version)` and
/// `setSystemHostOpen('changelogOpen', true)`). An empty `target_version`
/// shows the list from the top.
pub fn open(session: &Entity<Session>, target_version: &str, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|_| ChangelogDialog {
        session: session.clone(),
        target_version: target_version.trim().to_string(),
        sections: Vec::new(),
        current_id: None,
        selected: None,
        language: String::new(),
        loading: true,
        error: String::new(),
    });
    let mut spec = host::DialogSpec::popover(width_5xl).footer(footer);
    spec.height = Some(dialog_height);
    host::open(DIALOG, dialog.clone(), spec, window, cx);
    ChangelogDialog::load(&dialog, cx);
}

struct ChangelogDialog {
    session: Entity<Session>,
    target_version: String,
    sections: Vec<ChangelogSection>,
    /// `currentId`: the section of the running version.
    current_id: Option<String>,
    /// The version whose notes are shown.
    selected: Option<String>,
    /// `activeLanguage`.
    language: String,
    loading: bool,
    error: String,
}

/// `fetchChangelogReleases(version)`: pages of GitHub releases until ten of
/// the channel are collected.
async fn fetch_releases(
    h: std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>,
    version: String,
) -> Result<Vec<Release>, String> {
    let channel = changelog_channel(&version, &current_version());
    let mut releases: Vec<Release> = Vec::new();
    for page in 1..=CHANGELOG_MAX_PAGES {
        let url = format!("{GITHUB_RELEASES_URL}?per_page={GITHUB_RELEASES_PER_PAGE}&page={page}");
        let headers = HashMap::from([(
            "Accept".to_string(),
            "application/vnd.github+json".to_string(),
        )]);
        let response = h
            .external_api()
            .github_releases(url, headers)
            .await
            .map_err(|e| e.to_string())?;
        if response.status != 200 {
            return Err(format!(
                "GitHub release request failed ({}).",
                response.status
            ));
        }
        let data: Value = serde_json::from_str(&response.data).map_err(|e| e.to_string())?;
        if let Some(message) = data.get("message").and_then(Value::as_str) {
            return Err(message.to_string());
        }
        let has_more = data
            .as_array()
            .is_some_and(|a| a.len() >= GITHUB_RELEASES_PER_PAGE);
        releases.extend(normalize_release_list(channel, &data));
        if changelog_fetch_done(releases.len(), has_more) {
            break;
        }
    }
    releases.truncate(CHANGELOG_RELEASE_LIMIT);
    Ok(releases)
}

impl ChangelogDialog {
    fn load(this: &Entity<Self>, cx: &mut App) {
        let (session, version) = {
            let d = this.read(cx);
            (d.session.clone(), d.target_version.clone())
        };
        let Some(backend) = session.read(cx).backend.clone() else {
            return this.update(cx, |d, cx| {
                d.loading = false;
                d.error = t("dialog.change_log.failed_to_load", cx).to_string();
                cx.notify();
            });
        };
        let locale = vrcx_0_native_kit::i18n::current_locale(cx);
        let this = this.clone();
        cx.spawn(async move |cx| {
            let target = version.clone();
            let result = backend
                .call_async(move |h| fetch_releases(h, version))
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            cx.update(|cx| {
                this.update(cx, |d, cx| {
                    d.loading = false;
                    match result {
                        Ok(releases) => {
                            d.sections = build_changelog_sections(&releases);
                            d.current_id = find_changelog_release(&releases, &current_version())
                                .map(|r| r.canonical_version.clone());
                            // `scrollTo(targetId)`: the target's notes open.
                            d.selected = find_changelog_release(&releases, &target)
                                .map(|r| r.canonical_version.clone())
                                .or_else(|| d.sections.first().map(|s| s.id.clone()));
                            let langs: Vec<String> = d
                                .sections
                                .iter()
                                .flat_map(|s| s.entries.iter().map(|e| e.lang.clone()))
                                .collect();
                            d.language = resolve_preferred_changelog_language(&langs, locale);
                        }
                        Err(message) => {
                            d.error = if message.trim().is_empty() {
                                t("dialog.change_log.failed_to_load", cx).to_string()
                            } else {
                                message
                            };
                        }
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }

    /// The languages the sections offer, first label per language.
    fn language_options(&self) -> Vec<(String, String)> {
        let mut options: Vec<(String, String)> = Vec::new();
        for entry in self.sections.iter().flat_map(|s| s.entries.iter()) {
            if !options.iter().any(|(lang, _)| *lang == entry.lang) {
                options.push((entry.lang.clone(), entry.label.clone()));
            }
        }
        options
    }
}

/// `MarkdownLink`: the underlined primary link, opened outside.
fn markdown_view(id: impl Into<gpui::ElementId>, markdown: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .w_full()
        .min_w_0()
        .text_size(px(text::SM))
        .line_height(px(text::SM * 1.625))
        .text_color(p.get("foreground"))
        .child(
            TextView::markdown(id, SharedString::from(soft_breaks_to_hard(markdown)))
                .selectable(true)
                .stream_fade(false)
                .on_link_click(|url, _, _, cx| {
                    let lower = url.to_ascii_lowercase();
                    if lower.starts_with("https://") || lower.starts_with("http://") {
                        cx.open_url(url);
                    }
                }),
        )
        .into_any_element()
}

/// `ChangelogReleaseSection`.
fn section_view(
    section: &ChangelogSection,
    language: &str,
    is_current: bool,
    prefs: &vrcx_0_native_kit::dates::DatePrefs,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let langs: Vec<String> = section.entries.iter().map(|e| e.lang.clone()).collect();
    let preferred = resolve_preferred_changelog_language(&langs, language);
    let entry = section
        .entries
        .iter()
        .find(|e| e.lang == preferred)
        .or_else(|| section.entries.first());
    let published = if section.release.published_at.is_empty() {
        String::new()
    } else {
        format_date_filter(
            section.release.published_at.as_str(),
            DateFilter::Date,
            prefs,
        )
    };
    let body: AnyElement = match entry.filter(|e| !e.markdown.is_empty()) {
        Some(entry) => markdown_view(
            SharedString::from(format!("changelog-md-{}-{}", section.id, entry.lang)),
            &entry.markdown,
            cx,
        ),
        None => div()
            .text_color(p.get("muted-foreground"))
            .child(t("dialog.change_log.empty", cx))
            .into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .pb(px(24.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(text::BASE))
                        .line_height(px(text::BASE_LINE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(section.release.canonical_version.clone()),
                )
                .when(!published.is_empty(), |el| {
                    el.child(
                        div()
                            .mt(px(vrcx_0_native_kit::theme::baseline_margins(
                                &[(text::BASE, text::BASE_LINE), (text::XS, text::XS_LINE)],
                                cx,
                            )[1]))
                            .text_size(px(text::XS))
                            .line_height(px(text::XS_LINE))
                            .text_color(p.get("muted-foreground"))
                            .child(published),
                    )
                })
                .when(is_current, |el| {
                    el.child(
                        div().self_center().child(
                            Badge::new(t("dialog.change_log.current_version", cx))
                                .variant(BadgeVariant::Secondary),
                        ),
                    )
                }),
        )
        .when(!section.note.is_empty(), |el| {
            el.child(
                div()
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("border"))
                    .bg(p.alpha("muted", 40.))
                    .px(px(12.))
                    .py(px(8.))
                    .child(markdown_view(
                        SharedString::from(format!("changelog-note-{}", section.id)),
                        &section.note,
                        cx,
                    )),
            )
        })
        .child(div().min_w_0().child(body))
        .into_any_element()
}

/// `TabsTrigger` of the vertical version list.
fn version_tab(
    dialog: &Entity<ChangelogDialog>,
    section: &ChangelogSection,
    active: bool,
    dark: bool,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let id = section.id.clone();
    let pick = dialog.clone();
    let select = id.clone();
    div()
        .id(SharedString::from(format!("changelog-tab-{id}")))
        .flex()
        .items_center()
        .h(px(32.))
        .px(px(10.))
        .rounded(radius_md())
        .text_size(px(text::SM))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .border_1()
        .border_color(gpui::transparent_black())
        .when(active, |el| {
            el.text_color(p.get("foreground"))
                .bg(if dark {
                    p.alpha("input", 30.)
                } else {
                    p.get("background")
                })
                .when(dark, |el| el.border_color(p.get("input")))
        })
        .when(!active, |el| {
            let hover = p.get("foreground");
            el.text_color(p.alpha("foreground", 60.))
                .hover(move |s| s.text_color(hover))
        })
        .on_click(move |_, _, cx| {
            let id = select.clone();
            pick.update(cx, |d, cx| {
                d.selected = Some(id);
                cx.notify();
            });
        })
        .child(
            div()
                .truncate()
                .child(section.release.canonical_version.clone()),
        )
        .into_any_element()
}

impl Render for ChangelogDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let t_ = theme(cx);
        let p = t_.palette().clone();
        let dark = t_.is_dark();
        let prefs = date_prefs(self.session.read(cx));

        let options = self.language_options();
        let picker = (options.len() > 1).then(|| {
            let selected = options
                .iter()
                .position(|(lang, _)| *lang == self.language)
                .unwrap_or(0);
            let langs: Vec<String> = options.iter().map(|(l, _)| l.clone()).collect();
            let pick = this.clone();
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(icon("languages", 16., p.get("muted-foreground")))
                .child(
                    Select::new(
                        "changelog-language",
                        options.iter().map(|(_, label)| label.clone()),
                        selected,
                        140.,
                    )
                    .small()
                    .on_change(move |index, _, cx| {
                        if let Some(lang) = langs.get(index) {
                            let lang = lang.clone();
                            pick.update(cx, |d, cx| {
                                d.language = lang;
                                cx.notify();
                            });
                        }
                    }),
                )
        });

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .pr(px(32.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("dialog.change_log.header", cx)),
            )
            .children(picker);

        let notice = |message: SharedString| {
            div()
                .self_start()
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .p(px(12.))
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(message)
                .into_any_element()
        };
        let body: AnyElement = if self.loading {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_color(p.get("muted-foreground"))
                .child(spinner_sized("changelog-spinner", 16., p.get("foreground")))
                .child(t("dialog.change_log.loading", cx))
                .into_any_element()
        } else if !self.error.is_empty() {
            notice(SharedString::from(self.error.clone()))
        } else if self.sections.is_empty() {
            notice(t("dialog.change_log.empty", cx))
        } else {
            let selected = self
                .selected
                .clone()
                .or_else(|| self.sections.first().map(|s| s.id.clone()));
            let tabs = self
                .sections
                .iter()
                .map(|s| version_tab(&this, s, Some(&s.id) == selected.as_ref(), dark, cx))
                .collect::<Vec<_>>();
            let shown = self
                .sections
                .iter()
                .find(|s| Some(&s.id) == selected.as_ref())
                .map(|s| {
                    section_view(
                        s,
                        &self.language,
                        Some(&s.id) == self.current_id.as_ref(),
                        &prefs,
                        cx,
                    )
                });
            let older = div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(4.))
                .pb(px(8.))
                .text_size(px(text::XS))
                .text_color(p.get("muted-foreground"))
                .child(format!(
                    "{} \u{b7}",
                    t("dialog.change_log.older_releases", cx)
                ))
                .child(
                    div()
                        .id("changelog-older")
                        .cursor_pointer()
                        .text_color(p.get("primary"))
                        .underline()
                        .on_click(|_, _, cx| cx.open_url(LINK_RELEASES))
                        .child(t("dialog.change_log.view_on_github", cx)),
                );
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap(px(16.))
                .child(
                    ScrollArea::new("changelog-tabs")
                        .w(px(144.))
                        .h_full()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .rounded(radius_lg())
                                .bg(p.get("muted"))
                                .p(px(3.))
                                .children(tabs),
                        ),
                )
                .child(
                    ScrollArea::new("changelog-notes")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(24.))
                                .pr(px(8.))
                                .pt(px(1.))
                                .children(shown)
                                .child(older),
                        ),
                )
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .h_full()
            .min_h_0()
            .child(header)
            .child(body)
    }
}

/// `DialogFooter`: the support text, Support Development, Star on GitHub and
/// Close.
fn footer(_window: &mut Window, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    band(cx)
        .flex_wrap()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .child(t("dialog.change_log.support_title", cx)),
                )
                .child(
                    div()
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(t("dialog.change_log.support_description", cx)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Button::new(
                        "changelog-support",
                        t("dialog.change_log.support_development", cx),
                    )
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .icon("heart")
                    .on_click(|_, _, cx| cx.open_url(LINK_SPONSORS)),
                )
                .child(
                    Button::new("changelog-star", t("dialog.change_log.star_on_github", cx))
                        .size(ButtonSize::Sm)
                        .icon("star")
                        .on_click(|_, _, cx| cx.open_url(LINK_GITHUB)),
                )
                .child(
                    Button::new("changelog-close", t("common.actions.close", cx))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(|_, window, cx| host::close(DIALOG, window, cx)),
                ),
        )
        .into_any_element()
}

// ---------------------------------------------------- Post-update toast host

/// `loadPostUpdateChangelogToastState`: reads the three config values and,
/// when the version changed but nothing is to show, records the started
/// version (the web writes it before the toast).
async fn load_post_update_state(
    backend: &crate::backend::Backend,
    version: String,
) -> Option<PostUpdateState> {
    backend
        .call(move |h| {
            let auto_open = h.config_bool(TOAST_CONFIG_KEY, true);
            let last = h.config_string(LAST_STARTED_VERSION_CONFIG_KEY, "");
            let seen = h.config_string(SEEN_VERSION_CONFIG_KEY, "");
            let state = resolve_post_update_state(&version, &last, &seen, auto_open);
            if state.should_record_started_version && !state.should_show {
                let _ = h.config_set_values(vec![vrcx_0_contracts::ConfigWriteEntry {
                    key: vrcx_0_contracts::resolve_config_key(LAST_STARTED_VERSION_CONFIG_KEY),
                    value: state.current_version.clone(),
                }]);
            }
            state
        })
        .await
}

/// `markPostUpdateChangelogVersionSeen`.
fn mark_seen(session: &Entity<Session>, version: &str, cx: &mut App) {
    let version = version.trim().to_string();
    if version.is_empty() {
        return;
    }
    session.update(cx, |s, cx| {
        s.set_config(
            vec![
                (SEEN_VERSION_CONFIG_KEY, version.clone()),
                (LAST_STARTED_VERSION_CONFIG_KEY, version),
            ],
            cx,
        )
    });
}

/// `PostUpdateChangelogToastHost`: once per start, after the runtime
/// snapshot is in. With the auto-open setting the dialog opens; else a
/// toast with a "View changes" action does (and the version counts as seen
/// when the toast shows, as the toast has no close hook here).
pub fn post_update_toast(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    let session = session.clone();
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let Some(state) = load_post_update_state(&backend, current_version()).await else {
            return;
        };
        if !state.should_show {
            return;
        }
        cx.update(|cx| {
            mark_seen(&session, &state.current_version, cx);
            if state.auto_open {
                let _ = handle.update(cx, |_, window, cx| {
                    open(&session, &state.current_version, window, cx)
                });
                return;
            }
            let Some(toaster) = toaster(cx) else {
                return;
            };
            let display = format_release_display_version(&state.current_version);
            let display = if display.is_empty() {
                state.current_version.clone()
            } else {
                display
            };
            let title = t_with("dialog.change_log.toast_title", &[("value", display)], cx);
            let description = t("dialog.change_log.toast_description", cx);
            let label = t("dialog.change_log.view_changes", cx);
            let version = state.current_version.clone();
            let options = ToastOptions::new(ToastKind::Info, title)
                .description(description)
                .timeout(Some(std::time::Duration::from_millis(15_000)))
                // `PostUpdateChangelogToastHost`: `position: 'bottom-right'`.
                .position(ToastPosition::BottomRight)
                .action(label, move |window, cx| {
                    open(&session, &version, window, cx)
                })
                .close_button();
            toaster.update(cx, |toaster, cx| {
                toaster.show(options, cx);
            });
        });
    })
    .detach();
}
