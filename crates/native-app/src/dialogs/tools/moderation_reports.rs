//! The moderation reports (`ModerationReportsDialog.tsx`): the reports
//! the user submitted to VRChat (`appVrchatToolsModerationReportsGet`),
//! open or closed, filtered by content type, paged with "load more".

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Window};
use serde_json::Value;
use vrcx_0_contracts::vrchat_requests::ModerationReportType;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant, Tabs};
use vrcx_0_native_kit::dates::{format_date_filter, DateFilter};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::{user_facing_error, EmptyVariant};
use vrcx_0_native_kit::overlay::{Select, Tooltip};
use vrcx_0_native_kit::page::{empty_state, loading_state};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, text_features, theme};

use crate::entity::actions::{self, toast, AvatarTarget, WorldTarget};
use crate::entity::text::date_prefs;
use crate::session::Session;

/// `sm:max-w-xl`.
const DIALOG_WIDTH: f32 = 576.;
/// The dialog's id on the dialog stack.
const DIALOG_ID: &str = "moderation-reports-dialog";

/// `reportTypeFilters`.
const TYPE_FILTERS: [&str; 5] = ["all", "user", "world", "avatar", "group"];

/// One `ModerationReportRecord`.
#[derive(Clone, Debug, Default, PartialEq)]
struct Report {
    id: String,
    kind: String,
    reason: String,
    description: String,
    content_id: String,
    content_name: String,
    thumbnail: String,
    created: String,
}

impl Report {
    fn parse(value: &Value) -> Self {
        let s = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        Self {
            id: s("id"),
            kind: s("type"),
            reason: s("reason"),
            description: s("description"),
            content_id: s("contentId"),
            content_name: s("contentName"),
            thumbnail: s("contentThumbnailImageUrl"),
            created: s("created"),
        }
    }
}

/// `mergeReports`: `next`'s reports whose id is not already in `current`,
/// appended.
fn merge_reports(current: &[Report], next: Vec<Report>) -> Vec<Report> {
    let mut merged = current.to_vec();
    for report in next {
        if !merged.iter().any(|r| r.id == report.id) {
            merged.push(report);
        }
    }
    merged
}

/// `unwrapVrchatResponse`'s failure: a non-2xx status or an `error` in the
/// body, as its message.
fn response_error(status: i32, data: &str, fallback: &str) -> Option<String> {
    let json = serde_json::from_str::<Value>(data).ok();
    let api_error = json
        .as_ref()
        .and_then(|j| j.get("error"))
        .filter(|e| e.is_object() || e.as_str().is_some_and(|s| !s.trim().is_empty()));
    if (200..300).contains(&status) && api_error.is_none() {
        return None;
    }
    Some(
        api_error
            .and_then(|e| {
                e.as_str()
                    .map(str::to_string)
                    .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_string))
            })
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| format!("{fallback} ({status})")),
    )
}

/// `{ results, hasNext }` of a page response.
fn parse_page(data: &str) -> (Vec<Report>, bool) {
    let json = serde_json::from_str::<Value>(data).unwrap_or(Value::Null);
    let rows = json
        .get("results")
        .or(Some(&json))
        .and_then(Value::as_array)
        .map(|rows| rows.iter().map(Report::parse).collect())
        .unwrap_or_default();
    let has_next = json.get("hasNext").and_then(Value::as_bool) == Some(true);
    (rows, has_next)
}

fn report_type(filter: &str) -> Option<ModerationReportType> {
    match filter {
        "user" => Some(ModerationReportType::User),
        "world" => Some(ModerationReportType::World),
        "avatar" => Some(ModerationReportType::Avatar),
        "group" => Some(ModerationReportType::Group),
        _ => None,
    }
}

/// `contentTypeLabelKeys`.
fn type_label_key(kind: &str) -> Option<&'static str> {
    match kind {
        "user" => Some("view.search.user.header"),
        "avatar" => Some("view.search.avatar.header"),
        "world" => Some("view.search.world.header"),
        "group" => Some("view.search.group.header"),
        _ => None,
    }
}

enum Load {
    Loading,
    Ready {
        reports: Vec<Report>,
        has_next: bool,
    },
    Failed(String),
}

struct ModerationReportsDialog {
    session: Entity<Session>,
    closed: bool,
    filter: usize,
    load: Load,
    loading_more: bool,
    /// The newest request wins (`active` in the effect).
    request: u64,
}

impl ModerationReportsDialog {
    fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let mut dialog = Self {
            session,
            closed: false,
            filter: 0,
            load: Load::Loading,
            loading_more: false,
            request: 0,
        };
        dialog.reload(cx);
        dialog
    }

    fn fetch(
        &self,
        offset: usize,
        cx: &App,
    ) -> Option<impl std::future::Future<Output = Result<(Vec<Report>, bool), String>>> {
        let s = self.session.read(cx);
        let backend = s.backend.clone()?;
        let user_id = s.user_id.to_string();
        let closed = self.closed;
        let kind = report_type(TYPE_FILTERS[self.filter]);
        Some(async move {
            backend
                .call_async(move |h| async move {
                    let response = h
                        .vrchat_remote()
                        .moderation_reports(user_id, offset as i32, closed, kind)
                        .await
                        .map_err(|e| e.to_string())?;
                    match response_error(
                        response.status,
                        &response.data,
                        "VRChat tool request failed",
                    ) {
                        Some(e) => Err(e),
                        None => Ok(parse_page(&response.data)),
                    }
                })
                .await
                .unwrap_or_else(|| Err(String::new()))
        })
    }

    /// The list's mount: the first page for the tab and type.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.request += 1;
        self.load = Load::Loading;
        self.loading_more = false;
        let request = self.request;
        let Some(fetch) = self.fetch(0, cx) else {
            self.load = Load::Failed(String::new());
            return;
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = fetch.await;
            let _ = this.update(cx, |d, cx| {
                if d.request != request {
                    return;
                }
                d.load = match result {
                    Ok((reports, has_next)) => Load::Ready { reports, has_next },
                    Err(e) => Load::Failed(e),
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// `handleLoadMore`.
    fn load_more(&mut self, cx: &mut Context<Self>) {
        let Load::Ready { reports, .. } = &self.load else {
            return;
        };
        let Some(fetch) = self.fetch(reports.len(), cx) else {
            return;
        };
        self.loading_more = true;
        let request = self.request;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = fetch.await;
            let _ = this.update(cx, |d, cx| {
                if d.request != request {
                    return;
                }
                d.loading_more = false;
                match result {
                    Ok((next, has_next)) => {
                        if let Load::Ready { reports, .. } = &d.load {
                            d.load = Load::Ready {
                                reports: merge_reports(reports, next),
                                has_next,
                            };
                        }
                    }
                    Err(e) => {
                        let title = t("dialog.moderation_reports.failed_to_load", cx);
                        let description =
                            user_facing_error(&e, &t("common.error.failed_to_load_data", cx));
                        toast(ToastKind::Error, format!("{title}: {description}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for ModerationReportsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();

        // `DialogHeader`.
        let header = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(text::BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("dialog.moderation_reports.header", cx)),
            )
            .child(
                div()
                    .text_color(p.get("muted-foreground"))
                    .child(t("dialog.moderation_reports.description", cx)),
            );

        let tabs_this = this.clone();
        let tabs = Tabs::new(
            "moderation-reports-tabs",
            [
                t("dialog.moderation_reports.status_open", cx),
                t("dialog.moderation_reports.status_closed", cx),
            ],
        )
        .selected(usize::from(self.closed))
        .on_select(move |ix, _, cx| {
            tabs_this.update(cx, |d, cx| {
                let closed = ix == 1;
                if d.closed != closed {
                    d.closed = closed;
                    d.reload(cx);
                }
            });
        });
        let filter_this = this.clone();
        let filter = Select::new(
            "moderation-reports-type",
            TYPE_FILTERS
                .iter()
                .map(|v| t(&format!("dialog.moderation_reports.type_filter.{v}"), cx)),
            self.filter,
            128.,
        )
        .on_change(move |ix, _, cx| {
            filter_this.update(cx, |d, cx| {
                if d.filter != ix {
                    d.filter = ix;
                    d.reload(cx);
                }
            });
        });
        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(tabs)
            .child(div().flex_shrink_0().child(filter));

        let body: AnyElement = match &self.load {
            Load::Loading => {
                loading_state("moderation-reports-loading", "", EmptyVariant::Panel, cx)
                    .into_any_element()
            }
            Load::Failed(error) => empty_state(
                t("dialog.moderation_reports.failed_to_load", cx),
                Some(error),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element(),
            Load::Ready { reports, .. } if reports.is_empty() => empty_state(
                if self.closed {
                    t("dialog.moderation_reports.empty_closed", cx)
                } else {
                    t("dialog.moderation_reports.empty_open", cx)
                },
                None,
                EmptyVariant::Panel,
                cx,
            )
            .icon("flag")
            .into_any_element(),
            Load::Ready { reports, has_next } => {
                let rows = reports.iter().enumerate().map(|(ix, r)| row(ix, r, cx));
                let load_more = has_next.then(|| {
                    let more_this = this.clone();
                    div().flex().justify_center().child(
                        Button::new("moderation-reports-more", t("common.load_more", cx))
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .loading(self.loading_more)
                            .disabled(self.loading_more)
                            .on_click(move |_, _, cx| {
                                more_this.update(cx, |d, cx| d.load_more(cx));
                            }),
                    )
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .rounded(radius_lg())
                            .border_1()
                            .border_color(p.get("border"))
                            .children(rows),
                    )
                    .children(load_more)
                    .into_any_element()
            }
        };

        div().flex().flex_col().gap(px(16.)).child(header).child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(toolbar)
                .child(body),
        )
    }
}

/// `ModerationReportRow`.
fn row(ix: usize, report: &Report, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let name = if report.content_name.is_empty() {
        report.content_id.clone()
    } else {
        report.content_name.clone()
    };
    let kind = report.kind.as_str();
    let fallback = || icon("flag", 16., p.get("muted-foreground"));
    let thumb = div()
        .size(px(40.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .bg(p.get("muted"))
        .rounded(if kind == "user" { px(20.) } else { radius_md() })
        .child(if report.thumbnail.is_empty() {
            fallback().into_any_element()
        } else {
            RemoteImage::new(report.thumbnail.clone())
                .size_hint(40.)
                .rounded(if kind == "user" { 20. } else { 6. })
                .fallback(fallback())
                .into_any_element()
        });

    // Opening the content: user, avatar, world and group.
    let id = report.content_id.clone();
    let title = name.clone();
    let opens = !id.is_empty() && matches!(kind, "user" | "avatar" | "world" | "group");
    let kind_owned = kind.to_string();
    let label = div()
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
        .font_weight(FontWeight::MEDIUM)
        .child(SharedString::from(name));
    let label: AnyElement = if opens {
        label
            .id(SharedString::from(format!("moderation-report-{ix}-open")))
            .cursor_pointer()
            .hover(|s| s.text_color(p.get("foreground")))
            .on_click(move |_, window, cx| {
                let (id, title) = (id.clone(), title.clone());
                match kind_owned.as_str() {
                    "user" => actions::open_user((id, title), window, cx),
                    "world" => actions::open_world(
                        WorldTarget {
                            target: id,
                            title,
                            ..Default::default()
                        },
                        window,
                        cx,
                    ),
                    "avatar" => actions::open_avatar(
                        AvatarTarget {
                            avatar_id: id,
                            title,
                            seed: None,
                        },
                        window,
                        cx,
                    ),
                    _ => actions::open_group((id, title), window, cx),
                }
            })
            .into_any_element()
    } else {
        label.into_any_element()
    };

    let prefs = cx
        .try_global::<crate::entity::AppSession>()
        .map(|s| date_prefs(s.0.read(cx)))
        .unwrap_or_default();
    let date = (!report.created.is_empty()).then(|| {
        div()
            .ml_auto()
            .flex_shrink_0()
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .text_color(p.get("muted-foreground"))
            .font_features(text_features(&["tnum"]))
            .child(format_date_filter(
                report.created.as_str(),
                DateFilter::Long,
                &prefs,
            ))
    });
    let type_label = match type_label_key(kind) {
        Some(key) => t(key, cx).to_string(),
        None => kind.to_string(),
    };
    let summary = [type_label, report.reason.clone()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    let line = |text: String, color| {
        div()
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .text_color(color)
            .child(SharedString::from(text))
    };
    let description = (!report.description.is_empty()).then(|| {
        Tooltip::new(
            SharedString::from(format!("moderation-report-{ix}-description")),
            line(report.description.clone(), p.alpha("muted-foreground", 80.)),
            report.description.clone(),
        )
        .pre_wrap()
    });

    let mut el = div()
        .id(SharedString::from(format!("moderation-report-{ix}")))
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(12.))
        .py(px(10.))
        .hover(|s| s.bg(p.get("state-hover-surface")))
        .child(thumb)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_baseline()
                        .gap(px(12.))
                        .child(label)
                        .children(date),
                )
                .child(line(summary, p.get("muted-foreground")))
                .children(description),
        );
    if ix > 0 {
        el = el.border_t_1().border_color(p.get("border"));
    }
    el.into_any_element()
}

/// Opens the dialog.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let state = cx.new(|cx| ModerationReportsDialog::new(session.clone(), cx));
    crate::dialogs::host::open(
        DIALOG_ID,
        state,
        crate::dialogs::host::DialogSpec::popover(|viewport| {
            DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)
        }),
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(id: &str) -> Report {
        Report {
            id: id.into(),
            ..Default::default()
        }
    }

    #[test]
    fn merging_skips_reports_already_loaded() {
        let merged = merge_reports(&[report("a"), report("b")], vec![report("b"), report("c")]);
        let ids: Vec<&str> = merged.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
    }

    #[test]
    fn a_page_reads_results_and_has_next() {
        let (rows, has_next) = parse_page(
            r#"{"results":[{"id":"r1","type":"user","contentId":"usr_1","contentName":"A"}],"hasNext":true}"#,
        );
        assert!(has_next);
        assert_eq!(rows[0].content_name, "A");
        let (rows, has_next) = parse_page(r#"{"hasNext":"yes"}"#);
        assert!(rows.is_empty() && !has_next);
    }

    #[test]
    fn type_filters_map_to_report_types() {
        assert_eq!(report_type("all"), None);
        assert_eq!(report_type("world"), Some(ModerationReportType::World));
        assert_eq!(type_label_key("group"), Some("view.search.group.header"));
        assert_eq!(type_label_key("other"), None);
    }

    #[test]
    fn response_errors_read_the_api_message() {
        assert_eq!(response_error(200, "{}", "x"), None);
        assert_eq!(
            response_error(403, r#"{"error":{"message":"no"}}"#, "x").as_deref(),
            Some("no")
        );
        assert_eq!(response_error(500, "", "x").as_deref(), Some("x (500)"));
    }
}
