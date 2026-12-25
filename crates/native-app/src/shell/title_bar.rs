//! `AppTitleBar`: the title bar over the shell.

use crate::entity::modal::{confirm, Confirm};
use crate::revisions::{Seen, Topic};
use gpui::{Animation, AnimationExt, Hsla, MouseButton};
use serde_json::{json, Value};
use vrcx_0_application::social::plan_mark_all_seen;
use vrcx_0_contracts::notifications::NotificationListQueryInput;
use vrcx_0_native_kit::components::{kbd, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{format_date_filter, DateFilter, DatePrefs};
use vrcx_0_native_kit::i18n::t_with;
use vrcx_0_native_kit::overlay::{Align, ContextMenu, HoverCard};
use vrcx_0_native_kit::panels::{ToastKind, ToastOptions};
use vrcx_0_native_kit::theme::Mode;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::*;

/// `TitleBarButton` / `TITLE_BAR_ICON_BUTTON_CLASS`: a ghost `icon-sm`
/// (`size-7 rounded-md`), muted until hovered, with its tooltip below.
fn title_icon(id: &'static str, name: &str, tip: SharedString, p: &Palette) -> AnyElement {
    let (rest, on) = (p.get("muted-foreground"), p.get("foreground"));
    let hover = p.get("state-hover-surface");
    let button = div()
        .id(id)
        .group(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(radius_md())
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(icon(name, 16., rest).group_hover(id, move |s| s.text_color(on)));
    Tooltip::new(id, button, tip)
        .side(Side::Bottom)
        .into_any_element()
}

/// A `TitleBarButton` without its tooltip, for buttons with a hover card or
/// a pressed state (`STATUS_BAR_TOGGLE_ACTIVE`: `bg-(--state-selected-surface)
/// text-foreground`).
fn title_button(
    id: &'static str,
    icon_el: impl FnOnce(Hsla) -> gpui::Svg,
    pressed: bool,
    p: &Palette,
) -> gpui::Stateful<gpui::Div> {
    let (rest, on) = (p.get("muted-foreground"), p.get("foreground"));
    let (hover, selected, selected_hover) = (
        p.get("state-hover-surface"),
        p.get("state-selected-surface"),
        p.get("state-selected-hover-surface"),
    );
    div()
        .id(id)
        .group(id)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(radius_md())
        .cursor_pointer()
        .when(pressed, move |el| el.bg(selected))
        .hover(move |s| s.bg(if pressed { selected_hover } else { hover }))
        .child(icon_el(if pressed { on } else { rest }).group_hover(id, move |s| s.text_color(on)))
}

/// `StatusBarHoverCard`'s content: icon, title and state, the description,
/// an optional extra, then the `Click` / `Right-click` key hints.
type CardAction = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
struct CardSpec {
    icon: &'static str,
    title: SharedString,
    state: Option<SharedString>,
    description: Option<SharedString>,
    /// `StatusBarHoverCard`'s `children`, a muted note after the description.
    extra: Option<SharedString>,
    click: Option<SharedString>,
    right_click: Option<SharedString>,
    click_label: SharedString,
    right_click_label: SharedString,
    /// `app_menu.title_bar_card.sidebar_mode_blocked`-style extra button.
    action: Option<(SharedString, CardAction)>,
}

fn status_card(id: &'static str, trigger: impl IntoElement, spec: CardSpec) -> HoverCard {
    // `delay={400} closeDelay={100}`, `side="bottom" align="end" w-72`.
    HoverCard::new(id, trigger)
        .side(Side::Bottom)
        .align(Align::End)
        .width(288.)
        .delays(
            std::time::Duration::from_millis(400),
            std::time::Duration::from_millis(100),
        )
        .content(move |_, cx| {
            let p = theme(cx).palette().clone();
            let spec = spec.clone();
            let muted = p.get("muted-foreground");
            let hint = |key: SharedString, text: SharedString| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(kbd(key, cx))
                    .child(div().text_color(muted).child(text))
            };
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(icon(spec.icon, 16., muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(text::SM))
                                .line_height(px(text::SM_LINE))
                                .font_weight(FontWeight::MEDIUM)
                                .child(spec.title.clone()),
                        )
                        .children(
                            spec.state
                                .clone()
                                .map(|state| div().flex_none().text_color(muted).child(state)),
                        ),
                )
                .children(
                    spec.description
                        .clone()
                        .map(|text| div().text_color(muted).child(text)),
                )
                .children(
                    spec.extra
                        .clone()
                        .map(|text| div().text_color(muted).child(text)),
                )
                .children(spec.action.clone().map(|(label, run)| {
                    div().flex().child(
                        Button::new(SharedString::from(format!("{id}-action")), label)
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Xs)
                            .icon("history")
                            .on_click(move |_, window, cx| run(window, cx)),
                    )
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .border_t_1()
                        .border_color(p.get("border"))
                        .pt(px(8.))
                        .children(
                            spec.click
                                .clone()
                                .map(|text| hint(spec.click_label.clone(), text)),
                        )
                        .children(
                            spec.right_click
                                .clone()
                                .map(|text| hint(spec.right_click_label.clone(), text)),
                        ),
                )
        })
}

/// `logoutFromReactShell`: the confirm, then `appVrchatAuthSessionEnd` with
/// `{ kind: 'logout' }`, a greeting toast, or `app_menu.messages.logout_failed`.
/// Only runs from the menu item's own click.
fn logout(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let options = Confirm {
        details: String::new(),
        title: t("common.actions.confirm", cx).to_string(),
        description: t("confirm.logout", cx).to_string(),
        confirm_text: t("dialog.alertdialog.confirm", cx).to_string(),
        cancel_text: t("dialog.alertdialog.cancel", cx).to_string(),
        destructive: false,
    };
    let session = session.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok {
                return;
            }
            let (backend, name) = {
                let s = session.read(cx);
                (
                    s.backend.clone(),
                    s.current_user
                        .get("displayName")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                )
            };
            let Some(backend) = backend else {
                return;
            };
            cx.spawn(async move |cx| {
                let result = backend
                    .call_async(move |h| async move {
                        let input = serde_json::from_value(json!({ "kind": "logout" }))
                            .map_err(|e| e.to_string())?;
                        h.end_login_session(input)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new()));
                cx.update(|cx| match result {
                    Ok(()) if !name.is_empty() => {
                        let title = t_with("message.auth.logout_greeting", &[("name", name)], cx);
                        crate::entity::actions::toast(ToastKind::Success, title, cx);
                    }
                    Ok(()) => {}
                    Err(e) => {
                        let title = if e.trim().is_empty() {
                            t("app_menu.messages.logout_failed", cx).to_string()
                        } else {
                            e
                        };
                        crate::entity::actions::toast(ToastKind::Error, title, cx);
                    }
                });
            })
            .detach();
        },
        window,
        cx,
    );
}

/// The unseen count and whether "Mark all read" has anything to do, over
/// the same rows the notification center loads (`NOTIFICATION_LIST_LOAD_LIMIT`).
fn notification_counts(h: &DesktopRuntimeHostState, owner: String) -> Option<(usize, bool)> {
    let rows = h
        .local_data()
        .notification_list_query(NotificationListQueryInput {
            user_id: owner,
            search: String::new(),
            filters: Vec::new(),
            per_table_limit: NOTIFICATION_LIST_LOAD_LIMIT * 2,
            limit: NOTIFICATION_LIST_LOAD_LIMIT,
            include_unseen: true,
            cursor: None,
        })
        .ok()?;
    // `isUnseenNotification`.
    let unseen = rows
        .iter()
        .filter(|r| (r.version == 2 || r.r#type == "friendRequest") && !r.seen && !r.expired)
        .count();
    let plan = plan_mark_all_seen(&rows, vrcx_0_native_kit::dates::now_ms());
    Some((unseen, !plan.read.is_empty() || !plan.dismiss.is_empty()))
}

/// `NOTIFICATION_LIST_LOAD_LIMIT`.
const NOTIFICATION_LIST_LOAD_LIMIT: i64 = 500;
/// How often the session's notification revision is looked at (no I/O).
const TICK: std::time::Duration = std::time::Duration::from_millis(500);
/// The wait between a projection and the re-read (the write lands first).
const SETTLE: std::time::Duration = std::time::Duration::from_millis(400);
/// The safety-net re-read.
const FALLBACK: std::time::Duration = std::time::Duration::from_secs(30);

/// `DOWNLOAD_PILL_COLLAPSED_WIDTH_PX` / `DOWNLOAD_PILL_EXPANDED_WIDTH_PX`.
const DOWNLOAD_PILL_COLLAPSED_WIDTH: f32 = 60.;
const DOWNLOAD_PILL_EXPANDED_WIDTH: f32 = 140.;

/// `formatUpdateReleaseDate`: the date, `-` when unset and the text itself
/// when it is not a date.
fn format_update_release_date(value: &str, prefs: &DatePrefs) -> String {
    if value.is_empty() {
        return "-".into();
    }
    let formatted = format_date_filter(value, DateFilter::Date, prefs);
    if formatted == "-" {
        value.to_string()
    } else {
        formatted
    }
}

/// `formatUpdateDownloadSize`: whole megabytes.
fn format_update_download_size(downloaded_bytes: u64) -> String {
    if downloaded_bytes == 0 {
        return "0 MB".into();
    }
    format!("{} MB", (downloaded_bytes as f64 / (1024. * 1024.)).round())
}

/// `TitleBarUpdateButton`: the update button in its hover card, a pill with
/// the download size and progress while the update downloads.
fn update_button(
    state: &crate::platform::app_update::State,
    prefs: DatePrefs,
    p: &Palette,
    cx: &App,
) -> AnyElement {
    use crate::platform::app_update::Phase;

    let release = state.latest_release.clone();
    let matching = state.has_matching_download();
    let downloaded = state.phase == Phase::Downloaded && matching;
    let downloading = state.phase == Phase::Downloading && matching;
    let percent = state.download_progress.min(100);
    let (bg, fg, hover) = if downloaded {
        (
            p.get("primary"),
            p.get("primary-foreground"),
            p.get("primary/80"),
        )
    } else {
        (
            p.get("secondary"),
            p.get("secondary-foreground"),
            p.get("secondary-hover"),
        )
    };
    let label = t("nav_menu.update", cx);
    let muted = p.get("muted-foreground");
    let button = div()
        .id(if downloading {
            "t-update-pill"
        } else {
            "t-update"
        })
        .flex()
        .flex_none()
        .h(px(24.))
        .overflow_hidden()
        .rounded(radius_md())
        .bg(bg)
        .text_color(fg)
        .hover(move |s| s.bg(hover))
        .cursor_pointer()
        .text_size(px(text::XS))
        .font_weight(FontWeight::MEDIUM)
        .on_click(move |_, window, cx| {
            // `autoDownloadState === 'downloading'` opens the dialog;
            // otherwise install (or open the release page).
            if crate::platform::app_update::state(cx).phase == Phase::Downloading {
                crate::dialogs::system::open_updater(window, cx);
            } else {
                crate::platform::app_update::open_or_install_latest(cx);
            }
        });
    let button = if downloading {
        button
            .flex_col()
            .items_stretch()
            .justify_center()
            .gap(px(2.))
            .px(px(8.))
            .py(px(2.))
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .text_size(px(8.))
                    .line_height(px(8.))
                    .whitespace_nowrap()
                    .child(div().font_weight(FontWeight::MEDIUM).child(label))
                    .child(
                        div()
                            .text_color(muted)
                            .child(format_update_download_size(state.downloaded_bytes)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(2.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(p.alpha("muted", 70.))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(gpui::relative(percent as f32 / 100.))
                            .bg(p.get("primary")),
                    ),
            )
            // `transition-[width] duration-300 ease-[cubic-bezier(0.23,1,0.32,1)]`:
            // the pill grows from 60px to 140px.
            .with_animation(
                "t-update-pill-grow",
                Animation::new(std::time::Duration::from_millis(300)),
                |el, delta| {
                    let eased = 1. - (1. - delta).powi(5);
                    el.w(px(DOWNLOAD_PILL_COLLAPSED_WIDTH
                        + (DOWNLOAD_PILL_EXPANDED_WIDTH
                            - DOWNLOAD_PILL_COLLAPSED_WIDTH)
                            * eased))
                },
            )
            .into_any_element()
    } else {
        button
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .child(label)
            .into_any_element()
    };

    let title = release
        .as_ref()
        .map(|r| r.title.clone())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| t("dialog.system.label.vrcx_0_update", cx).to_string());
    let version_or_dash = |version: Option<&String>| {
        version
            .filter(|v| !v.is_empty())
            .cloned()
            .unwrap_or_else(|| "-".into())
    };
    let rows: Vec<(SharedString, String)> = vec![
        (
            t("message.vrcx_updater.current_version", cx),
            version_or_dash(release.as_ref().map(|r| &r.current_version)),
        ),
        (
            t("message.vrcx_updater.latest_version", cx),
            version_or_dash(release.as_ref().map(|r| &r.latest_version)),
        ),
        (
            t("message.vrcx_updater.released", cx),
            format_update_release_date(
                release.as_ref().map_or("", |r| r.published_at.as_str()),
                &prefs,
            ),
        ),
    ];
    let progress_row = downloading.then(|| (t("nav_menu.update", cx), format!("{percent}%")));
    // `delay={150} closeDelay={80}`, `side="bottom" align="end" w-80 p-3`.
    HoverCard::new("t-update-card", button)
        .side(Side::Bottom)
        .align(Align::End)
        .width(320.)
        .padding(12.)
        .delays(
            std::time::Duration::from_millis(150),
            std::time::Duration::from_millis(80),
        )
        .content(move |_, cx| {
            let p = theme(cx).palette().clone();
            let (muted, on) = (p.get("muted-foreground"), p.get("foreground"));
            let row = |key: SharedString, value: String| {
                div()
                    .flex()
                    .gap(px(12.))
                    .child(div().flex_none().text_color(muted).child(key))
                    .child(div().min_w_0().truncate().text_color(on).child(value))
            };
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .text_size(px(text::XS))
                        .line_height(px(text::XS_LINE))
                        .children(rows.iter().cloned().map(|(k, v)| row(k, v)))
                        .children(progress_row.clone().map(|(k, v)| row(k, v))),
                )
        })
        .into_any_element()
}

/// The title bar's `KeyboardShortcut` keys (`SHORTCUT_KBD_CLASS`): `h-3.5
/// min-w-3.5 rounded-[3px] px-1 text-[9px] bg-background/45`.
fn title_kbd(label: &'static str, p: &Palette) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(14.))
        .min_w(px(14.))
        .px(px(4.))
        .rounded(px(3.))
        .bg(p.alpha("background", 45.))
        .text_size(px(9.))
        .line_height(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.get("muted-foreground"))
        .child(label)
        .into_any_element()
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

impl Shell {
    /// What the quick search does to jump to a page: sets the route.
    pub(super) fn quick_search_navigate(
        &self,
        cx: &mut Context<Self>,
    ) -> crate::dialogs::quick_search::Navigate {
        let shell = cx.entity().downgrade();
        std::rc::Rc::new(move |key: &str, cx: &mut App| {
            let key = key.to_string();
            let _ = shell.update(cx, |shell, cx| {
                shell.route = key.into();
                cx.notify();
            });
        })
    }

    /// Keeps the bell's unseen count live. The WebView's
    /// `vrcNotificationStore` follows `realtimeNotificationProjection`; here
    /// the count is re-read from the database when the session's
    /// `notifications_revision` moves (after [`SETTLE`], so the runtime's
    /// write has landed), and every [`FALLBACK`] as a safety net.
    pub(super) fn spawn_notification_poll(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut seen_revision = u64::MAX;
            let mut changes = Seen::new(Topic::Notifications);
            let mut last_read = std::time::Instant::now() - FALLBACK;
            loop {
                let state = this.update(cx, |shell, cx| {
                    let s = shell.session.read(cx);
                    (s.ready() && !shell.marking_all).then_some(s.notifications_revision)
                });
                let Ok(state) = state else { break };
                // Rows marked seen, cleared or deleted by another view.
                if state.is_some() && changes.changed() {
                    last_read = std::time::Instant::now() - FALLBACK;
                }
                let due = state.is_some_and(|rev| rev != seen_revision)
                    || last_read.elapsed() >= FALLBACK;
                if let (true, Some(rev)) = (due, state) {
                    if rev != seen_revision && seen_revision != u64::MAX {
                        cx.background_executor().timer(SETTLE).await;
                    }
                    let job = this.update(cx, |shell, cx| {
                        let s = shell.session.read(cx);
                        s.backend.clone().map(|b| (b, s.user_id.to_string()))
                    });
                    let (backend, owner) = match job {
                        Err(_) => break,
                        Ok(None) => {
                            cx.background_executor().timer(TICK).await;
                            continue;
                        }
                        Ok(Some(found)) => found,
                    };
                    seen_revision = rev;
                    last_read = std::time::Instant::now();
                    let counts = backend.call(move |h| notification_counts(h, owner)).await;
                    if let Some(Some((unseen, can_mark_all))) = counts {
                        let alive = this.update(cx, |shell, cx| {
                            if (shell.unseen, shell.can_mark_all) != (unseen, can_mark_all) {
                                shell.unseen = unseen;
                                shell.can_mark_all = can_mark_all;
                                cx.notify();
                            }
                            // `clearNotificationMenuIfNoUnseen`.
                            shell.session.update(cx, |s, cx| {
                                if std::mem::take(&mut s.notification_menu_clear)
                                    && unseen == 0
                                    && s.notified_menus.iter().any(|k| k == "notification")
                                {
                                    s.notified_menus.retain(|k| k != "notification");
                                    cx.notify();
                                }
                            });
                        });
                        if alive.is_err() {
                            break;
                        }
                    }
                }
                cx.background_executor().timer(TICK).await;
            }
        })
        .detach();
    }

    fn toast(&self, options: ToastOptions, cx: &mut Context<Self>) {
        self.toaster.update(cx, |toaster, cx| {
            toaster.show(options, cx);
        });
    }

    /// `markAllNotificationsRead`: `markAllNotificationsSeenWithFeedback`.
    pub(super) fn mark_all_notifications_read(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if self.marking_all {
            return;
        }
        // `markAllVrcNotificationsSeen`: group changes leave the drawer first.
        crate::notifications::hide_drawer_group_changes(cx);
        self.marking_all = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(|h| async move {
                    h.mark_all_notifications_seen(NOTIFICATION_LIST_LOAD_LIMIT)
                        .await
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                shell.marking_all = false;
                if matches!(result, Some(Ok(_))) {
                    crate::notifications::notify_changed(&shell.session, cx);
                }
                match result {
                    Some(Ok(done)) if !done.failed_ids.is_empty() => shell.toast(
                        ToastOptions::new(
                            ToastKind::Warning,
                            t(
                                "host.vrc_notification_center.toast.mark_all_seen_partially_failed",
                                cx,
                            ),
                        ),
                        cx,
                    ),
                    Some(Ok(_)) => {
                        crate::notifications::clear_menu_mark(&shell.session, cx);
                        shell.unseen = 0;
                        shell.can_mark_all = false;
                    }
                    other => {
                        let message = match other {
                            Some(Err(message)) if !message.is_empty() => message.into(),
                            _ => t(
                                "component.app_title_bar.toast.failed_to_mark_notifications_as_seen",
                                cx,
                            ),
                        };
                        shell.toast(ToastOptions::new(ToastKind::Error, message), cx);
                    }
                }
                // The next poll reloads the counts, as
                // `loadVrcNotificationsForCurrentUser` does.
                cx.notify();
            });
        })
        .detach();
    }

    /// `toggleAlwaysOnTop` (`setWindowAlwaysOnTop`, which is also stored).
    fn toggle_always_on_top(&mut self, cx: &mut Context<Self>) {
        let next = !(self.always_on_top || crate::platform::sidebar_mode::always_on_top());
        if crate::platform::sidebar_mode::set_always_on_top(next, cx) {
            self.always_on_top = next;
            cx.notify();
        }
    }

    /// The toggle's `setThemeModePreference`.
    fn set_theme_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let name = if mode == Mode::Dark { "dark" } else { "light" };
        crate::themes::apply::set_theme_mode(name, &self.session, window, cx);
        cx.notify();
    }

    pub(super) fn title_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let s = self.session.read(cx);
        let ready = s.ready();
        let right_open = self.side_panel_open(cx);
        let notification_center = s.pref_str("notificationLayout") == "notification-center";

        let sidebar = crate::platform::sidebar_mode::sidebar_mode(cx);
        // `runAfterRestoringNormalWindow(() => navigate(route))`.
        let go = |route: &'static str| {
            let shell = cx.entity().downgrade();
            move |_: &mut Window, cx: &mut App| {
                let shell = shell.clone();
                crate::platform::sidebar_mode::run_after_restoring_normal(cx, move |cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        shell.route = route.into();
                        cx.notify();
                    });
                });
            }
        };
        let link = |url: &'static str| move |_: &mut Window, cx: &mut App| cx.open_url(url);
        let menus = ready.then(|| {
            let app =
                DropdownMenu::new("menu-app", MenubarTrigger::new("menu-app-t", "VRCX-0-Syn"))
                    .menubar()
                    .entry(Item::new(t("app_menu.settings", cx)).on_select(go("settings")))
                    .entry(Item::new(t("app.routes.themes", cx)).on_select(go("themes")))
                    .entry(Item::new(t("app_menu.check_updates", cx)).on_select(
                        |window: &mut Window, cx: &mut App| {
                            crate::dialogs::system::open_updater(window, cx)
                        },
                    ))
                    // `runRestartApplication`: like Tauri's `restart`, GPUI's
                    // relaunches once this process has exited, so the profile
                    // and single-instance locks are free for the new copy.
                    .entry(Item::new(t("app_menu.restart", cx)).on_select(|_, cx| cx.restart()))
                    // `runStartBackgroundMode`: `startBackgroundModeForCurrentSession`.
                    .entry(
                        Item::new(t("app_menu.start_background_mode", cx)).on_select({
                            let session = self.session.clone();
                            let toaster = self.toaster.clone();
                            let failed = t(
                                "component.app_status_bar.toast.failed_to_start_background_mode",
                                cx,
                            );
                            move |_, cx| {
                                let Some(backend) = session.read(cx).backend.clone() else {
                                    tracing::warn!("app menu: no backend yet");
                                    return;
                                };
                                let ctx = crate::platform::Ctx { backend };
                                let (toaster, failed) = (toaster.clone(), failed.clone());
                                crate::platform::tray::start_background_then(
                                    &ctx,
                                    cx,
                                    move |result, cx| {
                                        if result.is_err() {
                                            toaster.update(cx, |toaster, cx| {
                                                toaster.show(
                                                    ToastOptions::new(ToastKind::Error, failed),
                                                    cx,
                                                );
                                            });
                                        }
                                    },
                                );
                            }
                        }),
                    )
                    .separator()
                    // `runLogout`: `logoutFromReactShell`.
                    .entry(
                        Item::new(t("app_menu.logout", cx))
                            .destructive()
                            .on_select({
                                let session = self.session.clone();
                                move |window, cx| logout(&session, window, cx)
                            }),
                    )
                    .entry(Item::new(t("app_menu.quit", cx)).on_select(|_, cx| {
                        // `exitApplication`.
                        crate::platform::tray::quit(cx)
                    }));
            let help = DropdownMenu::new(
                "menu-help",
                MenubarTrigger::new("menu-help-t", t("app_menu.help", cx)).narrow(),
            )
            .menubar()
            .width(232.)
            .entry(Item::new(t("nav_menu.changelog", cx)).on_select({
                let session = self.session.clone();
                move |window: &mut Window, cx: &mut App| {
                    crate::dialogs::system::open_changelog(&session, "", window, cx)
                }
            }))
            .entry(
                Item::new(t("app_menu.keyboard_shortcuts", cx))
                    .shortcut("Ctrl+/")
                    .on_select(|window: &mut Window, cx: &mut App| {
                        crate::dialogs::shortcuts::toggle(window, cx)
                    }),
            )
            .separator()
            .entry(Item::new(t("app_menu.send_feedback", cx)).on_select({
                let open_settings = go("settings");
                move |window: &mut Window, cx: &mut App| {
                    // `navigate('/settings?tab=feedback')`.
                    crate::route_params::set("settings", &[("tab", "feedback")], cx);
                    open_settings(window, cx)
                }
            }))
            .entry(Item::new(t("app_menu.report_issue", cx)).on_select(link(LINK_ISSUES)))
            .separator()
            .label(t("app_menu.community", cx))
            .entry(Item::new("GitHub").on_select(link(LINK_GITHUB)))
            .entry(Item::new("Discord").on_select(link(LINK_DISCORD)))
            .separator()
            .entry(
                Item::new(t("app_menu.about", cx))
                    .shortcut(crate::platform::app_version())
                    .on_select({
                        let session = self.session.clone();
                        move |window: &mut Window, cx: &mut App| {
                            crate::dialogs::system::open_about(&session, window, cx)
                        }
                    }),
            );
            div().h_full().flex_none().child(menubar(if sidebar {
                // `AppMenuBar showHelp={!sidebarWindowMode}`.
                vec![app.into_any_element()]
            } else {
                vec![app.into_any_element(), help.into_any_element()]
            }))
        });

        let entity = cx.entity();
        let actions = ready.then(|| {
            let control = p.get("vrcx-0-toolbar-control-surface");
            let control_hover = p.get("vrcx-0-toolbar-control-hover-surface");
            let vw = vrcx_0_native_kit::scale::css(window.viewport_size().width);
            let open_search = self.quick_search_navigate(cx);
            let quick_search = div()
                .id("quick-search")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .h(px(24.))
                // `min-[640px]:w-44 min-[960px]:w-56`; narrower, just the icon
                // (`min-w-7 px-2`).
                .map(|el| match vw {
                    w if w >= 960. => el.w(px(224.)).pl(px(6.)).pr(px(8.)),
                    w if w >= 640. => el.w(px(176.)).pl(px(6.)).pr(px(8.)),
                    _ => el.min_w(px(28.)).px(px(8.)),
                })
                .rounded(radius_md())
                .bg(control)
                .hover(move |s| s.bg(control_hover))
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    crate::dialogs::quick_search::open(open_search.clone(), window, cx)
                })
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("content-primary"))
                .child(icon("search", 12., p.get("content-primary")))
                .when(vw >= 640., |el| {
                    el.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(t("app_menu.quick_search", cx)),
                    )
                })
                // `hidden min-[760px]:inline-flex`.
                .when(vw >= 760., |el| {
                    el.child(
                        div()
                            .ml_auto()
                            .flex()
                            .gap(px(2.))
                            .child(title_kbd("Ctrl", &p))
                            .child(title_kbd("K", &p)),
                    )
                });
            let quick_search = status_card(
                "t-search-card",
                quick_search,
                CardSpec {
                    icon: "search",
                    title: t("app_menu.quick_search", cx),
                    state: None,
                    description: Some(t("app_menu.title_bar_card.quick_search", cx)),
                    extra: None,
                    click: Some(t("app_menu.title_bar_card.open_quick_search", cx)),
                    right_click: None,
                    click_label: t("status_bar.card.click", cx),
                    right_click_label: t("status_bar.card.right_click", cx),
                    action: None,
                },
            );
            // The bell (`notificationButton` in a `StatusBarHoverCard`, and a
            // `ContextMenu` when there is something to mark).
            let unseen = self.unseen;
            // `selectCanMarkAllSeen` also counts group changes in the drawer.
            let can_mark_all =
                self.can_mark_all || crate::notifications::drawer_recent_local_count(cx) > 0;
            let bell_button = {
                title_button(
                    "t-bell",
                    move |color| {
                        let bell = icon("bell", 16., color);
                        if unseen > 0 {
                            // `-rotate-12`.
                            bell.with_transformation(gpui::Transformation::rotate(gpui::radians(
                                -std::f32::consts::PI / 15.,
                            )))
                        } else {
                            bell
                        }
                    },
                    false,
                    &p,
                )
                .on_click({
                    // `setVrcNotificationCenterOpen(!open)` (the bell only
                    // shows in the notification-center layout).
                    move |_, window, cx| {
                        let window = window.window_handle();
                        crate::platform::sidebar_mode::run_after_restoring_normal(cx, move |cx| {
                            let _ = window.update(cx, |_, window, cx| {
                                crate::notifications::toggle(window, cx)
                            });
                        });
                    }
                })
                .when(unseen == 0 && !can_mark_all, |el| {
                    let shell = entity.downgrade();
                    let title = t("side_panel.notification_center.no_unseen_notifications", cx);
                    el.on_mouse_down(MouseButton::Right, move |_, _, cx| {
                        let title = title.clone();
                        let _ = shell.update(cx, |shell, cx| {
                            shell.toast(ToastOptions::new(ToastKind::Info, title), cx)
                        });
                    })
                })
                .when(unseen > 0, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(2.))
                            .right(px(4.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(px(12.))
                            .min_w(px(12.))
                            .px(px(2.))
                            .rounded_full()
                            .bg(p.get("primary"))
                            .text_color(p.get("primary-foreground"))
                            .text_size(px(7.))
                            .line_height(px(7.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(if unseen > 99 {
                                "99+".to_string()
                            } else {
                                unseen.to_string()
                            }),
                    )
                })
            };
            let menu_available = can_mark_all || self.marking_all;
            let bell_trigger = if menu_available {
                let shell = entity.downgrade();
                let marking = self.marking_all;
                ContextMenu::new("t-bell-menu", bell_button)
                    .width(192.)
                    .entry(
                        Item::new(t("nav_menu.mark_all_read", cx))
                            .disabled(marking)
                            .on_select(move |_, cx| {
                                let _ = shell
                                    .update(cx, |shell, cx| shell.mark_all_notifications_read(cx));
                            }),
                    )
                    .into_any_element()
            } else {
                bell_button.into_any_element()
            };
            let bell = status_card(
                "t-bell-card",
                bell_trigger,
                CardSpec {
                    icon: "bell",
                    title: t("side_panel.notification_center.title", cx),
                    state: Some(if unseen > 0 {
                        t_with(
                            "app_menu.title_bar_card.unseen",
                            &[("count", unseen.to_string())],
                            cx,
                        )
                    } else {
                        t("side_panel.notification_center.no_unseen_notifications", cx)
                    }),
                    description: Some(t("app_menu.title_bar_card.notification", cx)),
                    extra: None,
                    click: Some(t("app_menu.title_bar_card.open_notification_center", cx)),
                    right_click: menu_available.then(|| t("nav_menu.mark_all_read", cx)),
                    click_label: t("status_bar.card.click", cx),
                    right_click_label: t("status_bar.card.right_click", cx),
                    action: notification_center.then(|| {
                        let shell = entity.downgrade();
                        (
                            t("app_menu.title_bar_card.open_notification_history", cx),
                            std::rc::Rc::new(move |_: &mut Window, cx: &mut App| {
                                let shell = shell.clone();
                                crate::platform::sidebar_mode::run_after_restoring_normal(
                                    cx,
                                    move |cx| {
                                        let _ = shell.update(cx, |shell, cx| {
                                            shell.route = "notification".into();
                                            cx.notify();
                                        });
                                    },
                                );
                            }) as CardAction,
                        )
                    }),
                },
            );

            // `AnimatedThemeToggler`: sun while dark, moon while light; hidden
            // while a background image or a community theme controls the mode
            // (`themeToggleVisible`).
            let dark = theme(cx).is_dark();
            let theme_toggle = (!crate::themes::apply::mode_forced(cx)).then(|| {
                let shell = entity.downgrade();
                let rest = p.get("muted-foreground");
                let on = p.get("foreground");
                let hover = p.get("state-hover-surface");
                let button = div()
                    .id("t-theme")
                    .group("t-theme")
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .rounded(radius_md())
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(move |_, window, cx| {
                        let next = if dark { Mode::Light } else { Mode::Dark };
                        let _ =
                            shell.update(cx, |shell, cx| shell.set_theme_mode(next, window, cx));
                    })
                    .child(
                        icon(if dark { "sun" } else { "moon" }, 16., rest)
                            .group_hover("t-theme", move |s| s.text_color(on)),
                    );
                Tooltip::new("t-theme-tip", button, t("nav_tooltip.toggle_theme", cx))
                    .side(Side::Bottom)
            });

            // `alwaysOnTopButton`: Windows and macOS only.
            let pinned = self.always_on_top || crate::platform::sidebar_mode::always_on_top();
            let pin = cfg!(windows).then(|| {
                let shell = entity.downgrade();
                let button = title_button("t-pin", |color| icon("pin", 16., color), pinned, &p)
                    .on_click(move |_, _, cx| {
                        let _ = shell.update(cx, |shell, cx| shell.toggle_always_on_top(cx));
                    });
                status_card(
                    "t-pin-card",
                    button,
                    CardSpec {
                        icon: "pin",
                        title: t("app_menu.always_on_top", cx),
                        state: Some(t(
                            if pinned {
                                "status_bar.card.on"
                            } else {
                                "status_bar.card.off"
                            },
                            cx,
                        )),
                        description: Some(t("app_menu.title_bar_card.always_on_top", cx)),
                        extra: None,
                        click: Some(t(
                            if pinned {
                                "status_bar.card.turn_off"
                            } else {
                                "status_bar.card.turn_on"
                            },
                            cx,
                        )),
                        right_click: None,
                        click_label: t("status_bar.card.click", cx),
                        right_click_label: t("status_bar.card.right_click", cx),
                        action: None,
                    },
                )
            });
            // `sidebarWindowModeButton`.
            let blocked = crate::platform::sidebar_mode::blocked(cx);
            let sidebar_button = {
                let rest = p.get("muted-foreground");
                let on = p.get("foreground");
                let hover = p.get("state-hover-surface");
                let icon_name = if sidebar {
                    "unfold-horizontal"
                } else {
                    "fold-horizontal"
                };
                let label = t(
                    if sidebar {
                        "app_menu.restore_full_window"
                    } else {
                        "app_menu.enter_sidebar_mode"
                    },
                    cx,
                );
                let button = div()
                    .id("t-sidebar-mode")
                    .group("t-sidebar-mode")
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .rounded(radius_md())
                    .when(blocked, |el| el.opacity(0.5))
                    .when(!blocked, |el| el.cursor_pointer())
                    .hover(move |s| s.bg(hover))
                    .on_click(move |_, _, cx| {
                        if !crate::platform::sidebar_mode::blocked(cx) {
                            crate::platform::sidebar_mode::toggle(cx);
                        }
                    })
                    .child(
                        icon(icon_name, 16., rest)
                            .group_hover("t-sidebar-mode", move |s| s.text_color(on)),
                    );
                status_card(
                    "t-sidebar-mode-card",
                    button,
                    CardSpec {
                        icon: icon_name,
                        title: t("app_menu.enter_sidebar_mode", cx),
                        state: Some(t(
                            if sidebar {
                                "status_bar.card.on"
                            } else {
                                "status_bar.card.off"
                            },
                            cx,
                        )),
                        description: Some(t("app_menu.title_bar_card.sidebar_mode", cx)),
                        extra: blocked
                            .then(|| t("app_menu.title_bar_card.sidebar_mode_blocked", cx)),
                        click: Some(label),
                        right_click: None,
                        click_label: t("status_bar.card.click", cx),
                        right_click_label: t("status_bar.card.right_click", cx),
                        action: None,
                    },
                )
            };
            // The assistant button in its `StatusBarHoverCard`.
            let assistant = {
                let session = self.session.clone();
                let button = div()
                    .id("t-assistant-wrap")
                    .on_click(move |_, window, cx| {
                        crate::dialogs::assistant::open(&session, window, cx)
                    })
                    .child(title_button(
                        "t-assistant",
                        |color| icon("sparkles", 16., color),
                        false,
                        &p,
                    ));
                status_card(
                    "t-assistant-card",
                    button,
                    CardSpec {
                        icon: "sparkles",
                        title: t("assistant.title", cx),
                        state: None,
                        description: Some(t("assistant.empty_description", cx)),
                        extra: None,
                        click: Some(t("app_menu.title_bar_card.open_assistant", cx)),
                        right_click: None,
                        click_label: t("status_bar.card.click", cx),
                        right_click_label: t("status_bar.card.right_click", cx),
                        action: None,
                    },
                )
            };
            // The sidebar window layout: just search, the bell, theme, pin
            // and the mode button.
            let search_icon = {
                let open_search = self.quick_search_navigate(cx);
                div()
                    .id("t-search-wrap")
                    .on_click(move |_, window, cx| {
                        crate::dialogs::quick_search::open(open_search.clone(), window, cx)
                    })
                    .child(title_icon(
                        "t-search",
                        "search",
                        t("app_menu.quick_search", cx),
                        &p,
                    ))
            };
            // `showUpdateUi`: first in the actions, in the sidebar window too.
            let update = {
                let state = crate::platform::app_update::state(cx);
                state.should_show_update_ui().then(|| {
                    update_button(
                        &state,
                        crate::entity::text::date_prefs(self.session.read(cx)),
                        &p,
                        cx,
                    )
                })
            };
            let toggle = entity.clone();
            if sidebar {
                return div()
                    .flex()
                    .flex_none()
                    .h_full()
                    .items_center()
                    .gap(px(4.))
                    .px(px(4.))
                    .children(update)
                    .child(search_icon)
                    .child(bell)
                    .children(theme_toggle)
                    .children(pin)
                    .child(sidebar_button)
                    .into_any_element();
            }
            div()
                .flex()
                .flex_none()
                .h_full()
                .items_center()
                .gap(px(4.))
                .px(px(4.))
                .children(update)
                .child(quick_search)
                .when(notification_center, |el| el.child(bell))
                .child(assistant)
                .children(theme_toggle)
                .children(pin)
                .child(sidebar_button)
                .child(div().mx(px(2.)).w(px(1.)).h(px(16.)).bg(p.get("border")))
                .child(
                    div()
                        .id("t-right-sidebar-wrap")
                        .on_click(move |_, _, cx| {
                            toggle.update(cx, |shell, cx| shell.toggle_right_sidebar(cx));
                        })
                        .child(title_icon(
                            "t-right-sidebar",
                            if right_open {
                                "panel-right"
                            } else {
                                "panel-right-open"
                            },
                            t(
                                if right_open {
                                    "app_menu.hide_friends_sidebar"
                                } else {
                                    "app_menu.show_friends_sidebar"
                                },
                                cx,
                            ),
                            &p,
                        )),
                )
                .into_any_element()
        });

        let maximized = window.is_maximized();
        // `.vrcx-0-titlebar[data-window-sidebar-mode='true']` paints with the
        // side panel's surface.
        let surface = if sidebar {
            crate::themes::surface::SIDE_PANEL
        } else {
            crate::themes::surface::TITLEBAR
        };
        let frost = crate::themes::frost_layer(surface, gpui::px(0.), window, cx);
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(px(32.))
            .bg(p.get(surface))
            .children(frost)
            .text_color(p.get("foreground"))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .gap(px(8.))
                    .pr(px(12.))
                    .children(menus)
                    .child(
                        div()
                            .id("drag")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .window_control_area(WindowControlArea::Drag),
                    ),
            )
            .children(actions)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h_full()
                    .items_center()
                    .pl(px(8.))
                    .child(window_button(
                        "w-min",
                        "minus",
                        16.,
                        WindowControlArea::Min,
                        false,
                        &p,
                    ))
                    // No maximize in the sidebar window (`setWindowMaximizable(false)`).
                    .when(!sidebar, |el| {
                        el.child(window_button(
                            "w-max",
                            if maximized { "copy" } else { "square" },
                            12.,
                            WindowControlArea::Max,
                            false,
                            &p,
                        ))
                    })
                    .child(window_button(
                        "w-close",
                        "x",
                        16.,
                        WindowControlArea::Close,
                        true,
                        &p,
                    )),
            )
            .into_any_element()
    }
}
