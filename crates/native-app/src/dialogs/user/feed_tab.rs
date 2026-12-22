//! `UserDialogFeedTab` / `UserDialogFeedPanel` (`UserDialogFeedTab.tsx`):
//! the user's latest 50 feed rows (`feedRepository.queryFeedLatest` scoped
//! to the user), reached from the Info tab's Last activity. The rows draw
//! with its own cell renderers (the feed page's cells are private) (`FeedTypeIndicator`, `FeedDetailCell`).

use gpui::{div, prelude::*, AnyElement, App, Context, ElementId, Entity, SharedString, Window};
use vrcx_0_contracts::feed::{FeedLatestQueryInput, FeedRowOutput};
use vrcx_0_native_kit::components::{alert, spinner_sized, AlertVariant};
use vrcx_0_native_kit::dates::{format_compact_date_time, format_date_filter, DateFilter};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{page_back_button, toolbar_actions, toolbar_icon_button};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_md, text, text_features, theme};

use super::parts::call;
use super::UserDialog;
use crate::entity::text::date_prefs;
use crate::feed::cells::{detail_cell, type_cell};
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
    /// A query is out.
    loading: bool,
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
            loading: false,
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
        // Only the first load shows the spinner (the status it starts with):
        // a reload keeps the rows and the scroll until the new ones arrive.
        self.loading = true;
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
                tab.loading = false;
                settle(&mut tab.rows, &mut tab.status, result);
                cx.notify();
            });
        })
        .detach();
    }
}

/// Takes a finished query. A failed reload keeps what is shown.
fn settle<R>(rows: &mut Vec<R>, status: &mut Status, result: Result<Vec<R>, String>) {
    match result {
        Ok(new) => {
            *rows = new;
            *status = Status::Ready;
        }
        Err(_) if *status == Status::Ready => {}
        Err(_) => *status = Status::Error,
    }
}

impl Render for FeedTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // `mergeFeedRowsWithLiveEntries`: new rows land in the database
        // first, so a newer feed revision reloads the list.
        let revision = self.session.read(cx).feed_revision;
        if revision != self.revision && !self.loading {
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
                // `closeDialog(); navigate(buildFeedRoute([targetUserId]))`.
                super::super::host::close(super::DIALOG_ID, window, cx);
                crate::route_params::navigate_with(
                    "feed",
                    &[("userId", target.as_str())],
                    window,
                    cx,
                );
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
                        let compact = if compact.is_empty() {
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
                                        None,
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
                            .smooth_scroll_y(window, cx)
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
        entity_dialog_tab_content("user-dialog-feed", window, cx)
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

#[cfg(test)]
mod tests {
    use super::{settle, Status};

    #[test]
    fn a_failed_reload_keeps_the_rows() {
        let (mut rows, mut status) = (Vec::new(), Status::Running);
        settle::<u8>(&mut rows, &mut status, Err("x".into()));
        assert_eq!(status, Status::Error);
        settle(&mut rows, &mut status, Ok(vec![1]));
        assert_eq!((rows.as_slice(), &status), ([1].as_slice(), &Status::Ready));
        settle(&mut rows, &mut status, Err("x".into()));
        assert_eq!((rows.as_slice(), &status), ([1].as_slice(), &Status::Ready));
    }
}
