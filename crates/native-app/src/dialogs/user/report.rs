//! `UserReportDialog` with `userReportCategories` (`userReportOptions.ts`):
//! pick a category and reason from the VRChat config, describe it, and
//! report the user. Nothing is sent until the destructive Report button
//! is pressed.

use gpui::{div, prelude::*, App, Context, Entity, SharedString, Window};
use gpui_component::input::TextareaState;
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonVariant};
use vrcx_0_native_kit::forms::{field, field_description, field_group, label};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{text_area, textarea_state};
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::parts::{call, footer, header, response_ok};
use crate::entity::actions::toast;
use crate::entity::AppSession;
use crate::session::Session;

const DIALOG_ID: &str = "user-report-dialog";
/// `sm:max-w-lg`.
const DIALOG_WIDTH: f32 = 512.;

/// A `UserReportOption`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ReportOption {
    pub value: String,
    pub label: String,
    pub tooltip: String,
}

/// A `UserReportCategory`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ReportCategory {
    pub option: ReportOption,
    pub reasons: Vec<ReportOption>,
}

/// `reportOption`: the definition's text (else the value) and tooltip.
fn report_option(value: &str, definitions: &Value) -> ReportOption {
    let definition = definitions.get(value);
    let text_of = |k: &str| {
        definition
            .and_then(|d| d.get(k))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    ReportOption {
        value: value.to_string(),
        label: text_of("text")
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| value.to_string()),
        tooltip: text_of("tooltip").unwrap_or_default(),
    }
}

/// `reportOrder`.
fn report_order(value: &str, definitions: &Value) -> f64 {
    definitions
        .get(value)
        .and_then(|d| d.get("order"))
        .and_then(|o| match o {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        })
        .filter(|n| n.is_finite())
        .unwrap_or(f64::MAX)
}

/// `userReportCategories`: the categories (with reasons) the config offers
/// for reporting a user, in the config's order.
pub(super) fn user_report_categories(config: &Value) -> Vec<ReportCategory> {
    let empty = Value::Object(Default::default());
    let obj = |v: Option<&Value>| {
        v.filter(|v| v.is_object())
            .cloned()
            .unwrap_or(empty.clone())
    };
    let report_options = obj(config.get("reportOptions"));
    let user_options = obj(report_options.get("user"));
    let categories = obj(config.get("reportCategories"));
    let reasons = obj(config.get("reportReasons"));
    let mut rows: Vec<ReportCategory> = user_options
        .as_object()
        .map(|options| {
            options
                .iter()
                .map(|(category, keys)| ReportCategory {
                    option: report_option(category, &categories),
                    reasons: keys
                        .as_array()
                        .map(|keys| {
                            keys.iter()
                                .filter_map(Value::as_str)
                                .filter(|k| !k.trim().is_empty())
                                .map(|k| report_option(k, &reasons))
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .filter(|c| !c.reasons.is_empty())
                .collect()
        })
        .unwrap_or_default();
    rows.sort_by(|a, b| {
        report_order(&a.option.value, &categories)
            .partial_cmp(&report_order(&b.option.value, &categories))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rows
}

pub struct ReportDialog {
    session: Entity<Session>,
    target_id: String,
    target_label: String,
    categories: Vec<ReportCategory>,
    loading: bool,
    /// `category`, `reason`: indexes, `None` for nothing chosen.
    category: Option<usize>,
    reason: Option<usize>,
    description: Entity<TextareaState>,
    submitting: bool,
}

impl ReportDialog {
    fn new(
        session: Entity<Session>,
        target_id: String,
        target_label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t("dialog.user.report.description_placeholder", cx);
        let description = textarea_state(&placeholder, window, cx);
        let this = Self {
            session,
            target_id,
            target_label,
            categories: Vec::new(),
            loading: true,
            category: None,
            reason: None,
            description,
            submitting: false,
        };
        let backend = this.session.read(cx).backend.clone();
        cx.spawn(async move |this, cx| {
            let config = call(backend, |h| async move {
                let response = h.vrchat_config().get().await.map_err(|e| e.to_string())?;
                serde_json::from_str::<Value>(&response.data).map_err(|e| e.to_string())
            })
            .await
            .unwrap_or(Value::Null);
            let _ = this.update(cx, |d, cx| {
                d.categories = user_report_categories(&config);
                d.loading = false;
                cx.notify();
            });
        })
        .detach();
        this
    }

    fn selected(&self) -> Option<(&ReportCategory, &ReportOption)> {
        let category = self.categories.get(self.category?)?;
        let reason = category.reasons.get(self.reason?)?;
        Some((category, reason))
    }

    /// `submit`: `reportUser`, then close.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((category, reason)) = self.selected() else {
            return;
        };
        if self.target_id.is_empty() || self.submitting {
            return;
        }
        let (user_id, category, reason) = (
            self.target_id.clone(),
            category.option.value.clone(),
            reason.value.clone(),
        );
        let description = self.description.read(cx).value().to_string();
        self.submitting = true;
        super::super::host::set_busy(DIALOG_ID, true, cx);
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = call(backend, move |h| async move {
                let response = h
                    .vrchat_remote()
                    .report_user(user_id, category, reason, description)
                    .await
                    .map_err(|e| e.to_string())?;
                response_ok(response.status, &response.data)
            })
            .await;
            let _ = this.update_in(cx, |d, window, cx| {
                d.submitting = false;
                super::super::host::set_busy(DIALOG_ID, false, cx);
                match result {
                    Ok(()) => {
                        let text = t("dialog.user.success.report_sent", cx);
                        toast(ToastKind::Success, text, cx);
                        super::super::host::close(DIALOG_ID, window, cx);
                    }
                    Err(e) => {
                        let text: SharedString = if e.trim().is_empty() {
                            t("dialog.user.toast.failed_to_report_user", cx)
                        } else {
                            e.into()
                        };
                        toast(ToastKind::Error, text, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for ReportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let description =
            (!self.target_label.is_empty()).then(|| SharedString::from(self.target_label.clone()));
        let head = header(t("dialog.user.report.header", cx), description, cx);
        if self.categories.is_empty() {
            let message = if self.loading {
                SharedString::default()
            } else {
                t("dialog.user.report.no_options", cx)
            };
            return div().flex().flex_col().gap(px(16.)).child(head).child(
                div()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .child(message),
            );
        }
        let disabled = self.submitting;
        let width = DIALOG_WIDTH - 32.;
        // The first entry is the placeholder (`SelectValue placeholder`).
        let with_placeholder = |key: &str, labels: Vec<String>, cx: &App| -> Vec<SharedString> {
            std::iter::once(t(key, cx))
                .chain(labels.into_iter().map(SharedString::from))
                .collect()
        };
        let category_labels = with_placeholder(
            "dialog.user.report.category",
            self.categories
                .iter()
                .map(|c| c.option.label.clone())
                .collect(),
            cx,
        );
        let category_select = Select::new(
            "user-report-category",
            category_labels,
            self.category.map(|i| i + 1).unwrap_or(0),
            width,
        )
        .on_change({
            let this = this.clone();
            move |i, _, cx| {
                this.update(cx, |d, cx| {
                    d.category = i.checked_sub(1);
                    d.reason = None;
                    cx.notify();
                })
            }
        });
        let reasons = self
            .category
            .and_then(|i| self.categories.get(i))
            .map(|c| c.reasons.clone())
            .unwrap_or_default();
        let reason_labels = with_placeholder(
            "dialog.user.report.reason",
            reasons.iter().map(|r| r.label.clone()).collect(),
            cx,
        );
        let reason_select = Select::new(
            "user-report-reason",
            reason_labels,
            self.reason.map(|i| i + 1).unwrap_or(0),
            width,
        )
        .on_change({
            let this = this.clone();
            move |i, _, cx| {
                this.update(cx, |d, cx| {
                    d.reason = i.checked_sub(1);
                    cx.notify();
                })
            }
        });
        let category_tip = self
            .category
            .and_then(|i| self.categories.get(i))
            .map(|c| c.option.tooltip.clone())
            .filter(|t| !t.is_empty());
        let reason_tip = self
            .reason
            .and_then(|i| reasons.get(i))
            .map(|r| r.tooltip.clone())
            .filter(|t| !t.is_empty());
        let has_category = self.category.is_some();
        div().flex().flex_col().gap(px(16.)).child(head).child(
            field_group()
                .child(
                    field()
                        .child(label(t("dialog.user.report.category", cx), cx))
                        .child(
                            div()
                                .when(disabled, |el| el.opacity(0.5))
                                .child(category_select),
                        )
                        .children(category_tip.map(|tip| field_description(tip, cx))),
                )
                .child(
                    field()
                        .when(!has_category || disabled, |el| el.opacity(0.5))
                        .child(label(t("dialog.user.report.reason", cx), cx))
                        .child(reason_select)
                        .children(reason_tip.map(|tip| field_description(tip, cx))),
                )
                .child(
                    field()
                        .child(label(t("dialog.user.report.description", cx), cx))
                        .child(div().when(disabled, |el| el.opacity(0.5)).child(text_area(
                            &self.description,
                            window,
                            cx,
                        ))),
                ),
        )
    }
}

fn dialog_footer(state: &Entity<ReportDialog>, cx: &App) -> gpui::AnyElement {
    let d = state.read(cx);
    let (submitting, ready) = (d.submitting, d.selected().is_some());
    let submit = state.clone();
    footer(cx)
        .child(
            Button::new("user-report-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Outline)
                .disabled(submitting)
                .on_click(|_, window, cx| super::super::host::close(DIALOG_ID, window, cx)),
        )
        .child(
            Button::new("user-report-submit", t("dialog.user.modal.report", cx))
                .variant(ButtonVariant::Destructive)
                .disabled(submitting || !ready)
                .on_click(move |_, window, cx| submit.update(cx, |d, cx| d.submit(window, cx))),
        )
        .into_any_element()
}

/// Opens the dialog for the dialog's user (`reportOpen`).
pub(super) fn open(target_id: String, target_label: String, window: &mut Window, cx: &mut App) {
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let state = cx.new(|cx| ReportDialog::new(session, target_id, target_label, window, cx));
    let footer_state = state.clone();
    super::super::host::open(
        DIALOG_ID,
        state,
        super::super::host::DialogSpec::popover(|viewport| {
            DIALOG_WIDTH.min(f32::from(viewport.width) - 32.)
        })
        .footer(move |_, cx| dialog_footer(&footer_state, cx)),
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn config() -> Value {
        json!({
            "reportOptions": { "user": {
                "harassment": ["abuse", "  ", 3],
                "empty": [],
                "other": ["misc"],
            }},
            "reportCategories": {
                "harassment": { "text": "Harassment", "tooltip": "Be nice", "order": 2 },
                "other": { "text": "Other", "order": "1" },
            },
            "reportReasons": { "abuse": { "text": "Abuse", "tooltip": "t" } },
        })
    }

    #[test]
    fn categories_keep_reasons_and_sort_by_order() {
        let rows = user_report_categories(&config());
        let values: Vec<_> = rows.iter().map(|c| c.option.value.as_str()).collect();
        assert_eq!(values, ["other", "harassment"]);
        let harassment = &rows[1];
        assert_eq!(harassment.option.label, "Harassment");
        assert_eq!(harassment.option.tooltip, "Be nice");
        assert_eq!(harassment.reasons.len(), 1);
        assert_eq!(harassment.reasons[0].label, "Abuse");
        // A reason with no definition shows its value.
        assert_eq!(rows[0].reasons[0].label, "misc");
    }

    #[test]
    fn no_config_has_no_categories() {
        assert!(user_report_categories(&Value::Null).is_empty());
        assert!(user_report_categories(&json!({ "reportOptions": 1 })).is_empty());
    }
}
