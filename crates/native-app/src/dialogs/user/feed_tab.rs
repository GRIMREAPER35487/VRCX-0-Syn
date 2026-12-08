//! `UserDialogFeedTab` / `UserDialogFeedPanel` (`UserDialogFeedTab.tsx`):
//! the user's latest 50 feed rows (`feedRepository.queryFeedLatest` scoped
//! to the user), reached from the Info tab's Last activity. The rows draw
//! with its own cell renderers (the feed page's cells are private) (`FeedTypeIndicator`, `FeedDetailCell`).

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, ElementId, Entity, FontWeight, Hsla,
    SharedString, Window,
};
use vrcx_0_contracts::feed::{FeedLatestQueryInput, FeedRowOutput};
use vrcx_0_native_kit::components::{alert, icon, spinner_sized, AlertVariant};
use vrcx_0_native_kit::dates::{format_compact_date_time, format_date_filter, DateFilter};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{page_back_button, toolbar_actions, toolbar_icon_button};
use vrcx_0_native_kit::theme::Palette;
use vrcx_0_native_kit::theme::{radius_md, text, text_features, theme};

use super::parts::call;
use super::UserDialog;
use crate::entity::actions::navigate;
use crate::entity::location::Location;
use crate::entity::text::date_prefs;
use crate::roster::{status_of, Place};
use crate::session::Session;

/// `USER_DIALOG_FEED_LIMIT`.
pub(super) const FEED_LIMIT: i64 = 50;

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Running,
    Ready,
    Error,
}

/// The panel's state: the rows `queryFeedLatest` returned.
pub(super) struct FeedTab {
    session: Entity<Session>,
    target_id: String,
    rows: Vec<FeedRowOutput>,
    status: Status,
    generation: u64,
    /// The feed revision the rows were read at, to reload on new rows.
    revision: u64,
    dialog: Entity<UserDialog>,
}

impl FeedTab {
    fn new(
        session: Entity<Session>,
        target_id: String,
        dialog: Entity<UserDialog>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            session,
            target_id,
            rows: Vec::new(),
            status: Status::Running,
            generation: 0,
            revision: 0,
            dialog,
        };
        this.load(cx);
        this
    }

    /// `queryFeedLatest({ userId, scopedUserIds: [target], maxRows: 50 })`.
    fn load(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let (backend, user_id, revision) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.user_id.to_string(), s.feed_revision)
        };
        self.revision = revision;
        if user_id.is_empty() || self.target_id.is_empty() {
            self.status = Status::Ready;
            return;
        }
        self.status = Status::Running;
        let input = FeedLatestQueryInput {
            user_id,
            filters: Vec::new(),
            favorite_user_ids: Vec::new(),
            scoped_user_ids: vec![self.target_id.clone()],
            excluded_user_ids: Vec::new(),
            location_hidden_user_ids: Vec::new(),
            favorites_only: false,
            max_rows: FEED_LIMIT,
        };
        cx.spawn(async move |this, cx| {
            let result = call(backend, move |h| async move {
                h.local_data()
                    .query_feed_latest(input)
                    .map(|out| out.rows)
                    .map_err(|e| e.to_string())
            })
            .await;
            let _ = this.update(cx, |tab, cx| {
                if tab.generation != generation {
                    return;
                }
                match result {
                    Ok(rows) => {
                        tab.rows = rows;
                        tab.status = Status::Ready;
                    }
                    Err(_) => {
                        tab.rows = Vec::new();
                        tab.status = Status::Error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn text_of(v: &Option<String>) -> String {
    v.as_deref().unwrap_or("").trim().to_string()
}

/// `resolveFeedLocationForDisplay`: an Online row's "offline" is none.
fn shown_location(row: &FeedRowOutput) -> String {
    let location = text_of(&row.location);
    let state = location.to_lowercase();
    let offline = state == "offline" || state == "offline:offline" || state.starts_with("offline ");
    if row.r#type.as_deref() == Some("Online") && offline {
        String::new()
    } else {
        location
    }
}

/// `FeedTypeIndicator`: the type's 14px icon and its muted label.
fn type_cell(kind: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let muted = p.get("muted-foreground");
    let (name, color): (&str, Hsla) = match kind {
        "GPS" => ("map-pin", gpui::rgb(0x0ea5e9).into()),
        "Online" => ("log-in", p.get("status-online")),
        "Offline" => ("log-out", gpui::rgb(0x94a3b8).into()),
        "Status" => ("pencil-line", muted.opacity(0.7)),
        "Avatar" => ("person-standing", muted.opacity(0.7)),
        "Bio" => ("file-text", muted.opacity(0.7)),
        _ => ("", muted),
    };
    let label = if kind.is_empty() {
        SharedString::default()
    } else {
        t(&format!("view.feed.filters.{kind}"), cx)
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w(px(0.))
        .when(!name.is_empty(), |el| el.child(icon(name, 14., color)))
        .child(div().truncate().text_color(muted).child(label))
        .into_any_element()
}

/// `resolveFeedStatusMeta`'s dot colour.
fn status_color(status: &str, p: &Palette) -> Option<Hsla> {
    match status_of(status) {
        "active" => Some(p.get("status-online")),
        "join me" => Some(p.get("status-joinme")),
        "ask me" => Some(p.get("status-askme")),
        "busy" => Some(p.get("status-busy")),
        _ => None,
    }
}

/// `userStatusLabel` for a status string.
fn status_label(status: &str, cx: &App) -> String {
    let key = match status_of(status) {
        "active" => "dialog.user.status.online",
        "join me" => "dialog.user.status.join_me",
        "ask me" => "dialog.user.status.ask_me",
        "busy" => "dialog.user.status.busy",
        "offline" => "dialog.user.status.offline",
        _ => return status.to_string(),
    };
    t(key, cx).to_string()
}

/// `FeedStatusBadge`: a `size-2.5` dot and an optional muted label.
fn status_badge(status: &str, label: Option<String>, cx: &App) -> AnyElement {
    let p = theme(cx).palette();
    let dot = status_color(status, p).map(|c| div().flex_none().size(px(10.)).rounded_full().bg(c));
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .min_w(px(0.))
        .children(dot)
        .when_some(label, |el, label| {
            el.child(
                div()
                    .truncate()
                    .text_color(p.get("muted-foreground"))
                    .child(label),
            )
        })
        .into_any_element()
}

/// `FeedDetailCell`: a location link, a status change, the avatar name or
/// the bio. (The avatar line's author lookup is the feed page's.)
fn detail_cell(
    id: SharedString,
    row: &FeedRowOutput,
    session: &Entity<Session>,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette();
    match row.r#type.as_deref().unwrap_or("") {
        "GPS" | "Online" | "Offline" => {
            let location = shown_location(row);
            let place = Place::parse(&location);
            let target = if location.is_empty() {
                place.world_id.clone()
            } else {
                location
            };
            div()
                .min_w(px(0.))
                .max_w_full()
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(
                    Location::new(id, target, session)
                        .hint(text_of(&row.world_name))
                        .group_hint(text_of(&row.group_name))
                        .context_menu()
                        .launch_actions()
                        .disable_tooltip()
                        .previous_instances_disabled(place.world_id.is_empty())
                        .world_name_style(p.get("foreground").opacity(0.85), FontWeight::NORMAL),
                )
                .into_any_element()
        }
        "Status" => {
            if text_of(&row.status_description) == text_of(&row.previous_status_description) {
                let (prev, next) = (text_of(&row.previous_status), text_of(&row.status));
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w(px(0.))
                    .child(status_badge(&prev, Some(status_label(&prev, cx)), cx))
                    .child(icon("arrow-right", 16., p.get("muted-foreground")))
                    .child(status_badge(&next, Some(status_label(&next, cx)), cx))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w(px(0.))
                    .child(status_badge(&text_of(&row.status), None, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .child(text_of(&row.status_description)),
                    )
                    .into_any_element()
            }
        }
        "Avatar" => div()
            .truncate()
            .text_color(p.get("muted-foreground"))
            .child(text_of(&row.avatar_name))
            .into_any_element(),
        "Bio" => div()
            .truncate()
            .child(text_of(&row.bio).replace('\n', " "))
            .into_any_element(),
        _ => div().into_any_element(),
    }
}

impl Render for FeedTab {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // `mergeFeedRowsWithLiveEntries`: new rows land in the database
        // first, so a newer feed revision reloads the list.
        let revision = self.session.read(cx).feed_revision;
        if revision != self.revision && self.status != Status::Running {
            self.load(cx);
        }
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let dialog = self.dialog.clone();
        let target = self.target_id.clone();
        let back = page_back_button(
            "user-feed-back",
            t("dialog.user.info.header", cx),
            move |_, _, cx| {
                dialog.update(cx, |d, cx| {
                    d.tab = "info".into();
                    cx.notify();
                })
            },
            cx,
        );
        let open_label = t("nav_tooltip.feed", cx);
        let open_full = toolbar_icon_button(
            "user-feed-open",
            "arrow-up-right",
            open_label.clone(),
            false,
            false,
            false,
            move |_, window, cx| {
                // `closeDialog(); navigate(buildFeedRoute([targetUserId]))`:
                // the feed page has no scope parameter yet.
                let _ = &target;
                super::super::host::close(super::DIALOG_ID, window, cx);
                navigate("feed".to_string(), window, cx);
            },
        );
        let top = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_h(px(32.))
            .child(back)
            .child(
                div()
                    .text_size(px(text::SM))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(open_label),
            )
            .child(div().flex_1())
            .child(toolbar_actions().child(open_full));

        let body: AnyElement = match self.status {
            Status::Running => div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .min_h(px(208.))
                .text_size(px(text::SM))
                .text_color(muted)
                .child(spinner_sized("user-feed-spinner", 16., muted))
                .child(t("view.feed.loading.loading_feed_rows", cx))
                .into_any_element(),
            Status::Error => alert(
                "",
                t("view.feed.error.feed_query_failed", cx),
                AlertVariant::Destructive,
                cx,
            )
            .into_any_element(),
            Status::Ready if self.rows.is_empty() => div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .min_h(px(160.))
                .px(px(16.))
                .rounded(radius_md())
                .border_1()
                .border_dashed()
                .border_color(p.get("border"))
                .text_size(px(text::SM))
                .text_color(muted)
                .child(t(
                    "view.feed.empty.no_feed_rows_match_the_current_filters",
                    cx,
                ))
                .into_any_element(),
            Status::Ready => {
                let prefs = date_prefs(self.session.read(cx));
                let rows: Vec<AnyElement> = self
                    .rows
                    .iter()
                    .enumerate()
                    .map(|(i, row)| {
                        let created = row.created_at.clone().unwrap_or_default();
                        let compact = format_compact_date_time(created.as_str(), &prefs);
                        let compact = if compact.is_empty() || compact == "-" {
                            "-".to_string()
                        } else {
                            compact
                        };
                        let long = format_date_filter(created.as_str(), DateFilter::Long, &prefs);
                        let kind = row.r#type.clone().unwrap_or_default();
                        let hover = p.get("state-hover-surface");
                        div()
                            .id(("user-feed-row", i))
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .min_h(px(36.))
                            .px(px(8.))
                            .rounded(radius_md())
                            .text_size(px(text::XS))
                            .hover(move |s| s.bg(hover))
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(112.))
                                    .text_color(muted)
                                    .font_features(text_features(&["tnum"]))
                                    .child(hint_tooltip(
                                        ("user-feed-time", i),
                                        div().truncate().child(compact),
                                        long,
                                    )),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(112.))
                                    .min_w_0()
                                    .child(type_cell(&kind, cx)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(p.alpha("foreground", 80.))
                                    .child(detail_cell(
                                        SharedString::from(format!("user-feed-detail-{i}")),
                                        row,
                                        &self.session,
                                        cx,
                                    )),
                            )
                            .into_any_element()
                    })
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .min_h_0()
                    .flex_1()
                    .child(
                        div()
                            .id("user-feed-list")
                            .max_h(px(528.))
                            .min_h_0()
                            .flex_1()
                            .overflow_y_scroll()
                            .rounded(radius_md())
                            .border_1()
                            .border_color(p.get("border"))
                            .p(px(4.))
                            .children(rows),
                    )
                    .child(
                        div()
                            .text_center()
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .child(format!(
                                "{} {}",
                                self.rows.len(),
                                t("view.feed.label.rows", cx)
                            )),
                    )
                    .into_any_element()
            }
        };
        entity_dialog_tab_content("user-dialog-feed")
            .flex()
            .flex_col()
            .min_h_0()
            .gap(px(12.))
            .child(top)
            .child(body)
    }
}

/// `UserDialogFeedTab` for the dialog's user.
pub(super) fn feed_tab(
    d: &UserDialog,
    this: &Entity<UserDialog>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (session, user_id, dialog) = (d.session.clone(), d.user_id.clone(), this.clone());
    let key = ElementId::Name(format!("user-dialog-feed-state:{user_id}:{}", d.feed_epoch).into());
    window
        .use_keyed_state(key, cx, |_, cx| FeedTab::new(session, user_id, dialog, cx))
        .into_any_element()
}
