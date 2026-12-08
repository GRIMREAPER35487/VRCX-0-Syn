//! The purchase history (`PurchaseHistoryDialog.tsx`): the user's
//! VRChat+ store purchases (`appVrchatEconomyPurchasesGet`, paged) and
//! credit transactions (`appVrchatEconomyTransactionsGet`). Only GET
//! requests: nothing is bought here.

use std::cmp::Ordering;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, Hsla, SharedString, Window,
};
use serde_json::Value;
use vrcx_0_native_kit::components::{
    icon, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Tabs,
};
use vrcx_0_native_kit::dates::{format_date_filter, DateFilter, DatePrefs};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::{hint_tooltip, Select};
use vrcx_0_native_kit::page::{empty_state, loading_state};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, text_features, theme};

use crate::dialogs::world::store_tab::format_credits;
use crate::entity::actions;
use crate::entity::text::date_prefs;
use crate::entity::user::image_url;
use crate::session::Session;

/// `sm:max-w-2xl`.
const DIALOG_WIDTH: f32 = 672.;
/// The dialog's id on the dialog stack.
const DIALOG_ID: &str = "purchase-history-dialog";

/// `PURCHASE_PAGE_SIZE`, `TRANSACTION_LIMIT` and `MAX_PAGES`
/// (`vrchatEconomyRepository`).
const PURCHASE_PAGE_SIZE: usize = 50;
const TRANSACTION_LIMIT: i32 = 100;
const MAX_PAGES: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Purchases,
    Transactions,
}

/// `LoadState`.
enum Load {
    Loading,
    Ready(Vec<Value>),
    Failed(String),
}

/// One tab's rows and the newest request (`useEconomyRows`).
struct Rows {
    load: Load,
    request: u64,
}

struct PurchaseHistoryDialog {
    session: Entity<Session>,
    tab: Tab,
    /// `typeFilter`: `None` is `all`.
    type_filter: Option<String>,
    purchases: Rows,
    transactions: Rows,
    transactions_visited: bool,
}

fn text_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `Number(value)`: numbers and numeric strings; `NaN` as `None`.
fn number(value: &Value, key: &str) -> Option<f64> {
    match value.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

/// `Date.parse`, in milliseconds.
fn parse_ms(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text)
        .map(|d| d.timestamp_millis())
        .ok()
}

/// `loadPurchases`: only the user's own purchases, the newest first.
fn mine_newest_first(mut rows: Vec<Value>, user_id: &str) -> Vec<Value> {
    rows.retain(|p| text_of(p, "buyerId") == user_id);
    // `Date.parse(b) - Date.parse(a)`: an unparsable date compares equal.
    rows.sort_by(|a, b| {
        match (
            parse_ms(text_of(a, "purchaseDate")),
            parse_ms(text_of(b, "purchaseDate")),
        ) {
            (Some(a), Some(b)) => b.cmp(&a),
            _ => Ordering::Equal,
        }
    });
    rows
}

/// The distinct non-empty `listingType`s, in first-seen order.
fn purchase_types(rows: &[Value]) -> Vec<String> {
    let mut types: Vec<String> = Vec::new();
    for row in rows {
        let kind = text_of(row, "listingType");
        if !kind.is_empty() && !types.iter().any(|t| t == kind) {
            types.push(kind.to_string());
        }
    }
    types
}

/// The rows the type filter keeps.
fn filtered<'a>(rows: &'a [Value], filter: Option<&str>) -> Vec<&'a Value> {
    rows.iter()
        .filter(|p| filter.is_none_or(|f| text_of(p, "listingType") == f))
        .collect()
}

/// `economyImageUrl(undefined, listingImageId, 128)`.
fn listing_image(image_id: &str, endpoint: &str) -> String {
    if image_id.is_empty() {
        String::new()
    } else {
        image_url(&format!("file/{image_id}/1"), 128, endpoint)
    }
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

/// `records`: the objects of an array.
fn records(value: Value) -> Vec<Value> {
    match value {
        Value::Array(rows) => rows.into_iter().filter(Value::is_object).collect(),
        _ => Vec::new(),
    }
}

/// The transactions' `json.transactions`, or the array itself.
fn transaction_records(json: Value) -> Vec<Value> {
    match json {
        Value::Object(mut map) => records(map.remove("transactions").unwrap_or(Value::Null)),
        other => records(other),
    }
}

impl PurchaseHistoryDialog {
    fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let mut dialog = Self {
            session,
            tab: Tab::Purchases,
            type_filter: None,
            purchases: Rows {
                load: Load::Loading,
                request: 0,
            },
            transactions: Rows {
                load: Load::Loading,
                request: 0,
            },
            transactions_visited: false,
        };
        dialog.load(Tab::Purchases, cx);
        dialog
    }

    fn rows_mut(&mut self, tab: Tab) -> &mut Rows {
        match tab {
            Tab::Purchases => &mut self.purchases,
            Tab::Transactions => &mut self.transactions,
        }
    }

    /// `useEconomyRows`'s effect: the newest request wins.
    fn load(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let (backend, user_id) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.user_id.to_string())
        };
        let rows = self.rows_mut(tab);
        rows.request += 1;
        rows.load = Load::Loading;
        let request = rows.request;
        cx.notify();
        let Some(backend) = backend else {
            self.rows_mut(tab).load = Load::Failed(String::new());
            return;
        };
        cx.spawn(async move |this, cx| {
            let owner = user_id.clone();
            let result: Result<Vec<Value>, String> = backend
                .call_async(move |h| async move {
                    let remote = h.vrchat_remote();
                    match tab {
                        Tab::Purchases => {
                            let mut rows = Vec::new();
                            for page in 0..MAX_PAGES {
                                let response = remote
                                    .economy_purchases(
                                        owner.clone(),
                                        PURCHASE_PAGE_SIZE as i32,
                                        (page * PURCHASE_PAGE_SIZE) as i32,
                                    )
                                    .await
                                    .map_err(|e| e.to_string())?;
                                if let Some(e) = response_error(
                                    response.status,
                                    &response.data,
                                    "VRChat economy request failed",
                                ) {
                                    return Err(e);
                                }
                                let page_rows = records(
                                    serde_json::from_str(&response.data).unwrap_or(Value::Null),
                                );
                                let count = page_rows.len();
                                rows.extend(page_rows);
                                if count < PURCHASE_PAGE_SIZE {
                                    break;
                                }
                            }
                            Ok(mine_newest_first(rows, &owner))
                        }
                        Tab::Transactions => {
                            let response = remote
                                .economy_transactions(owner.clone(), TRANSACTION_LIMIT)
                                .await
                                .map_err(|e| e.to_string())?;
                            if let Some(e) = response_error(
                                response.status,
                                &response.data,
                                "VRChat economy request failed",
                            ) {
                                return Err(e);
                            }
                            Ok(transaction_records(
                                serde_json::from_str(&response.data).unwrap_or(Value::Null),
                            ))
                        }
                    }
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |d, cx| {
                let rows = d.rows_mut(tab);
                if rows.request != request {
                    return;
                }
                rows.load = match result {
                    Ok(rows) => Load::Ready(rows),
                    Err(e) => Load::Failed(e),
                };
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for PurchaseHistoryDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let prefs = date_prefs(self.session.read(cx));
        let endpoint = self.session.read(cx).endpoint.clone();

        let header = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(text::BASE))
                    .line_height(px(text::BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("dialog.purchase_history.header", cx)),
            )
            .child(
                div()
                    .text_color(p.get("muted-foreground"))
                    .child(t("dialog.purchase_history.description", cx)),
            );

        let types = match &self.purchases.load {
            Load::Ready(rows) => purchase_types(rows),
            _ => Vec::new(),
        };
        // A filter whose type is gone (after a refresh) shows as `all`.
        let filter = self
            .type_filter
            .clone()
            .filter(|f| types.iter().any(|t| t == f));

        let tabs_this = this.clone();
        let tabs = Tabs::new(
            "purchase-history-tabs",
            [
                t("dialog.purchase_history.purchases", cx),
                t("dialog.purchase_history.transactions", cx),
            ],
        )
        .selected(usize::from(self.tab == Tab::Transactions))
        .on_select(move |ix, _, cx| {
            tabs_this.update(cx, |d, cx| {
                d.tab = if ix == 1 {
                    Tab::Transactions
                } else {
                    Tab::Purchases
                };
                if ix == 1 && !d.transactions_visited {
                    d.transactions_visited = true;
                    d.load(Tab::Transactions, cx);
                }
                cx.notify();
            });
        });
        let type_select = (self.tab == Tab::Purchases && types.len() > 1).then(|| {
            let select_this = this.clone();
            let select_types = types.clone();
            let selected = filter
                .as_ref()
                .and_then(|f| types.iter().position(|t| t == f))
                .map_or(0, |i| i + 1);
            let options: Vec<SharedString> =
                std::iter::once(t("dialog.purchase_history.all_types", cx))
                    .chain(types.iter().map(|t| SharedString::from(t.clone())))
                    .collect();
            div().flex_shrink_0().child(
                Select::new("purchase-history-type", options, selected, 128.).on_change(
                    move |ix, _, cx| {
                        let value = ix.checked_sub(1).and_then(|i| select_types.get(i).cloned());
                        select_this.update(cx, |d, cx| {
                            d.type_filter = value;
                            cx.notify();
                        });
                    },
                ),
            )
        });
        let refresh_this = this.clone();
        let active = self.tab;
        let refresh = div().ml_auto().child(hint_tooltip(
            "purchase-history-refresh-tip",
            Button::new("purchase-history-refresh", "")
                .icon("refresh-cw")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .on_click(move |_, _, cx| {
                    refresh_this.update(cx, |d, cx| d.load(active, cx));
                }),
            t("common.actions.refresh", cx),
        ));
        let toolbar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(tabs)
            .children(type_select)
            .child(refresh);

        let body = match self.tab {
            Tab::Purchases => match &self.purchases.load {
                Load::Ready(rows) => {
                    let rows = filtered(rows, filter.as_deref());
                    if rows.is_empty() {
                        empty(t("dialog.purchase_history.empty_purchases", cx), true, cx)
                    } else {
                        list(
                            rows.iter()
                                .map(|row| purchase_row(row, &endpoint, &prefs, cx))
                                .collect(),
                            cx,
                        )
                    }
                }
                other => state_body(other, cx),
            },
            Tab::Transactions => match &self.transactions.load {
                Load::Ready(rows) if rows.is_empty() => empty(
                    t("dialog.purchase_history.empty_transactions", cx),
                    true,
                    cx,
                ),
                Load::Ready(rows) => list(
                    rows.iter()
                        .enumerate()
                        .map(|(ix, row)| transaction_row(ix, row, &prefs, cx))
                        .collect(),
                    cx,
                ),
                other => state_body(other, cx),
            },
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

fn empty(title: SharedString, with_icon: bool, cx: &App) -> AnyElement {
    let el = empty_state(title, None, EmptyVariant::Panel, cx);
    if with_icon { el.icon("receipt") } else { el }.into_any_element()
}

/// The loading and error states of a list.
fn state_body(load: &Load, cx: &App) -> AnyElement {
    match load {
        Load::Failed(error) => empty_state(
            t("dialog.purchase_history.failed_to_load", cx),
            Some(error),
            EmptyVariant::Panel,
            cx,
        )
        .into_any_element(),
        _ => loading_state("purchase-history-loading", "", EmptyVariant::Panel, cx)
            .into_any_element(),
    }
}

/// `ul.divide-y.rounded-lg.border`: rows with a rule between them.
fn list(rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .children(rows.into_iter().enumerate().map(|(ix, row)| {
            div()
                .when(ix > 0, |el| el.border_t_1().border_color(p.get("border")))
                .child(row)
        }))
        .into_any_element()
}

fn xs(el: gpui::Div) -> gpui::Div {
    el.text_size(px(text::XS)).line_height(px(text::XS_LINE))
}

fn truncated(el: gpui::Div) -> gpui::Div {
    el.min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
}

fn row_shell() -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(12.))
        .py(px(10.))
}

/// `PurchaseRow`.
fn purchase_row(purchase: &Value, endpoint: &str, prefs: &DatePrefs, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let fallback = || icon("receipt", 16., muted);
    let image = listing_image(text_of(purchase, "listingImageId"), endpoint);
    let thumb = div()
        .size(px(40.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(radius_md())
        .bg(p.get("muted"))
        .child(if image.is_empty() {
            fallback().into_any_element()
        } else {
            RemoteImage::new(image)
                .size_hint(40.)
                .rounded(6.)
                .fallback(fallback())
                .into_any_element()
        });
    let price = number(purchase, "purchasePrice").unwrap_or(0.);
    let inactive = purchase.get("purchaseActive") == Some(&Value::Bool(false));
    let kind = text_of(purchase, "listingType");
    let name = match text_of(purchase, "listingDisplayName") {
        "" => text_of(purchase, "listingId"),
        name => name,
    };
    let is_gift = purchase.get("isGift").is_some_and(|v| {
        v.as_bool().unwrap_or(false)
            || v.as_f64().is_some_and(|n| n != 0.)
            || v.as_str().is_some_and(|s| !s.is_empty())
    });
    let seller = text_of(purchase, "sellerDisplayName");
    let summary = [
        kind.to_string(),
        if seller.is_empty() {
            String::new()
        } else {
            t_with(
                "dialog.purchase_history.seller",
                &[("name", seller.to_string())],
                cx,
            )
            .to_string()
        },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" \u{b7} ");
    let end = text_of(purchase, "purchaseEndDate");
    let mut dates = format_date_filter(text_of(purchase, "purchaseDate"), DateFilter::Long, prefs);
    if !end.is_empty() && kind != "permanent" {
        dates.push_str(" \u{b7} ");
        dates.push_str(&t_with(
            "dialog.purchase_history.ends",
            &[("date", format_date_filter(end, DateFilter::Long, prefs))],
            cx,
        ));
    }
    let price_label = if price > 0. {
        format_credits(price)
    } else {
        t("economy.free", cx).to_string()
    };
    row_shell()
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
                        .items_center()
                        .gap(px(6.))
                        .child(
                            truncated(
                                div()
                                    .text_size(px(text::SM))
                                    .line_height(px(text::SM_LINE))
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(inactive, |el| el.text_color(muted)),
                            )
                            .child(SharedString::from(name.to_string())),
                        )
                        .when(is_gift, |el| {
                            el.child(
                                Badge::new(t("dialog.purchase_history.gift", cx))
                                    .variant(BadgeVariant::Secondary),
                            )
                        })
                        .when(inactive, |el| {
                            el.child(
                                Badge::new(t("dialog.purchase_history.inactive", cx))
                                    .variant(BadgeVariant::Outline),
                            )
                        }),
                )
                .child(truncated(xs(div()).text_color(muted)).child(SharedString::from(summary)))
                .child(
                    truncated(xs(div()).text_color(p.alpha("muted-foreground", 80.)))
                        .font_features(text_features(&["tnum"]))
                        .child(SharedString::from(dates)),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .font_weight(FontWeight::MEDIUM)
                .font_features(text_features(&["tnum"]))
                .child(SharedString::from(price_label)),
        )
        .into_any_element()
}

/// `TransactionParty`: the label and the name, opening the user when it
/// has an id.
fn party(ix: usize, label_key: &str, user_id: &str, name: &str, cx: &App) -> Option<AnyElement> {
    if name.is_empty() {
        return None;
    }
    let p = theme(cx).palette().clone();
    let user_id = user_id.to_string();
    let title = name.to_string();
    let who = div().child(SharedString::from(name.to_string()));
    let who: AnyElement = if user_id.is_empty() {
        who.into_any_element()
    } else {
        who.id(SharedString::from(format!(
            "purchase-party-{label_key}-{ix}"
        )))
        .cursor_pointer()
        .hover(|s| s.text_color(p.get("foreground")))
        .on_click(move |_, window, cx| {
            actions::open_user((user_id.clone(), title.clone()), window, cx);
        })
        .into_any_element()
    };
    Some(
        truncated(div())
            .flex()
            .gap(px(4.))
            .child(t(label_key, cx))
            .child(who)
            .into_any_element(),
    )
}

/// `TransactionRow`.
fn transaction_row(ix: usize, tx: &Value, prefs: &DatePrefs, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let amount = number(tx, "amount").unwrap_or(0.);
    let balance = number(tx, "balance").filter(|b| b.is_finite());
    let listing = text_of(tx, "listingDisplayName");
    let reason = text_of(tx, "reasonLabel");
    let title = [listing, reason, text_of(tx, "transactionLineId")]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("");
    let meta = [
        format_date_filter(text_of(tx, "date"), DateFilter::Long, prefs),
        text_of(tx, "platform").to_string(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" \u{b7} ");
    let emerald: Hsla = gpui::rgb(0x34d399).into();
    row_shell()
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
                        .items_center()
                        .gap(px(6.))
                        .child(
                            truncated(
                                div()
                                    .text_size(px(text::SM))
                                    .line_height(px(text::SM_LINE))
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(SharedString::from(title.to_string())),
                        )
                        .when(!reason.is_empty() && !listing.is_empty(), |el| {
                            el.child(
                                Badge::new(SharedString::from(reason.to_string()))
                                    .variant(BadgeVariant::Secondary),
                            )
                        }),
                )
                .child(
                    xs(div())
                        .flex()
                        .min_w_0()
                        .gap(px(8.))
                        .text_color(muted)
                        .children(party(
                            ix,
                            "dialog.purchase_history.from",
                            text_of(tx, "fromUserId"),
                            text_of(tx, "fromUserDisplayName"),
                            cx,
                        ))
                        .children(party(
                            ix,
                            "dialog.purchase_history.to",
                            text_of(tx, "toUserId"),
                            text_of(tx, "toUserDisplayName"),
                            cx,
                        )),
                )
                .child(
                    truncated(xs(div()).text_color(p.alpha("muted-foreground", 80.)))
                        .font_features(text_features(&["tnum"]))
                        .child(SharedString::from(meta)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .items_end()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .font_weight(FontWeight::MEDIUM)
                        .font_features(text_features(&["tnum"]))
                        .when(amount > 0., |el| el.text_color(emerald))
                        .child(SharedString::from(format!(
                            "{}{}",
                            if amount > 0. { "+" } else { "" },
                            format_credits(amount)
                        ))),
                )
                .children(balance.map(|b| {
                    xs(div())
                        .text_color(muted)
                        .font_features(text_features(&["tnum"]))
                        .child(t_with(
                            "dialog.purchase_history.balance",
                            &[("value", format_credits(b))],
                            cx,
                        ))
                })),
        )
        .into_any_element()
}

/// Opens the dialog.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let state = cx.new(|cx| PurchaseHistoryDialog::new(session.clone(), cx));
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
    use serde_json::json;

    #[test]
    fn purchases_keep_the_users_own_newest_first() {
        let rows = vec![
            json!({"buyerId": "usr_me", "purchaseId": "old", "purchaseDate": "2024-01-01T00:00:00Z"}),
            json!({"buyerId": "usr_other", "purchaseId": "x", "purchaseDate": "2025-01-01T00:00:00Z"}),
            json!({"buyerId": "usr_me", "purchaseId": "new", "purchaseDate": "2025-06-01T00:00:00Z"}),
        ];
        let kept = mine_newest_first(rows, "usr_me");
        let ids: Vec<&str> = kept.iter().map(|r| text_of(r, "purchaseId")).collect();
        assert_eq!(ids, ["new", "old"]);
    }

    #[test]
    fn types_are_distinct_and_filter_the_rows() {
        let rows = vec![
            json!({"listingType": "permanent"}),
            json!({"listingType": "subscription"}),
            json!({"listingType": "permanent"}),
            json!({}),
        ];
        assert_eq!(purchase_types(&rows), ["permanent", "subscription"]);
        assert_eq!(filtered(&rows, None).len(), 4);
        assert_eq!(filtered(&rows, Some("permanent")).len(), 2);
    }

    #[test]
    fn transactions_come_from_the_wrapper_or_the_array() {
        let wrapped = json!({"transactions": [{"amount": 1}, 5]});
        assert_eq!(transaction_records(wrapped).len(), 1);
        assert_eq!(transaction_records(json!([{"a": 1}, {"b": 2}])).len(), 2);
        assert!(transaction_records(json!("x")).is_empty());
    }

    #[test]
    fn numbers_read_like_javascript_number() {
        let row = json!({"a": 5, "b": "7", "c": "x"});
        assert_eq!(number(&row, "a"), Some(5.));
        assert_eq!(number(&row, "b"), Some(7.));
        assert_eq!(number(&row, "c"), None);
        assert_eq!(number(&row, "d"), None);
    }

    #[test]
    fn listing_images_use_the_file_url() {
        assert_eq!(listing_image("", "https://api.vrchat.cloud/api/1"), "");
        assert_eq!(
            listing_image("file_0a1b-2c", "https://api.vrchat.cloud/api/1"),
            "https://api.vrchat.cloud/api/1/image/file_0a1b-2c/1/128"
        );
    }
}
