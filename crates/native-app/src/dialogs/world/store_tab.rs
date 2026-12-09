//! The Store tab: `EconomyStoreListings` (`storeId`'s listings, read only)
//! and its `StoreListingCard`, with `useOwnedEconomyItems` marking what the
//! current user owns. Only GET requests: nothing is bought here.

use std::collections::HashSet;

use gpui::{div, prelude::*, AnyElement, Context, Entity, FontWeight, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::{t, t_count, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{empty_state, loading_state};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::{b, group_digits, num, response_json, s, strings, WorldDialog};
use crate::entity::user::image_url;

/// `LoadState['status']`, with `Idle` before the first request.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Status {
    #[default]
    Idle,
    Loading,
    Ready,
    Error,
}

/// `EconomyStoreListings`' state and `useOwnedEconomyItems`' result.
#[derive(Default)]
pub(super) struct State {
    status: Status,
    listings: Vec<Value>,
    error: String,
    owned_listings: HashSet<String>,
    owned_products: HashSet<String>,
    /// Bumped by each request, so a stale answer is dropped.
    generation: u64,
}

/// `PURCHASE_PAGE_SIZE` and `MAX_PAGES` of `getPurchases`.
const PURCHASE_PAGE_SIZE: i32 = 50;
const MAX_PAGES: i32 = 40;

impl WorldDialog {
    /// `vrchatEconomyRepository.getStoreListings({ storeId })`, then
    /// `useOwnedEconomyItems`.
    pub(super) fn load_store(&mut self, cx: &mut Context<Self>) {
        let store_id = s(self.world.as_ref(), "storeId").to_string();
        if store_id.is_empty() {
            return;
        }
        self.store.status = Status::Loading;
        self.store.error.clear();
        self.store.generation += 1;
        let generation = self.store.generation;
        self.run(
            cx,
            move |h| async move {
                let response = h
                    .vrchat_remote()
                    .economy_store(store_id)
                    .await
                    .map_err(|e| e.to_string())?;
                let json = response_json(&response, "VRChat economy request failed")?;
                Ok::<Vec<Value>, String>(
                    json.get("listings")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter(|v| v.is_object()).cloned().collect())
                        .unwrap_or_default(),
                )
            },
            move |d, result, cx| {
                if d.store.generation != generation {
                    return;
                }
                match result {
                    Ok(listings) => {
                        let any = !listings.is_empty();
                        d.store.listings = listings;
                        d.store.status = Status::Ready;
                        if any {
                            d.load_owned(cx);
                        }
                    }
                    Err(error) => {
                        d.store.error = error;
                        d.store.status = Status::Error;
                    }
                }
                cx.notify();
            },
        );
    }

    /// `useOwnedEconomyItems`: `getPurchases`, then `ownedFromPurchases`.
    fn load_owned(&mut self, cx: &mut Context<Self>) {
        let user_id = self.current_user_id(cx);
        if user_id.is_empty() {
            return;
        }
        let generation = self.store.generation;
        let buyer = user_id.clone();
        self.run(
            cx,
            move |h| async move {
                let mut purchases: Vec<Value> = Vec::new();
                for page in 0..MAX_PAGES {
                    let response = h
                        .vrchat_remote()
                        .economy_purchases(
                            buyer.clone(),
                            PURCHASE_PAGE_SIZE,
                            page * PURCHASE_PAGE_SIZE,
                        )
                        .await
                        .ok()?;
                    let json = response_json(&response, "").ok()?;
                    let rows: Vec<Value> = json
                        .as_array()
                        .map(|a| a.iter().filter(|v| v.is_object()).cloned().collect())
                        .unwrap_or_default();
                    let count = rows.len() as i32;
                    purchases.extend(rows);
                    if count < PURCHASE_PAGE_SIZE {
                        break;
                    }
                }
                Some(purchases)
            },
            move |d, purchases, cx| {
                if d.store.generation != generation {
                    return;
                }
                let mut listings = HashSet::new();
                let mut products = HashSet::new();
                // `ownedFromPurchases`.
                for purchase in purchases.unwrap_or_default() {
                    if !b(Some(&purchase), "purchaseActive")
                        || s(Some(&purchase), "buyerId") != user_id
                    {
                        continue;
                    }
                    let listing = s(Some(&purchase), "listingId");
                    if !listing.is_empty() {
                        listings.insert(listing.to_string());
                    }
                    for product in purchase
                        .get("products")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let id = s(Some(product), "id");
                        if !id.is_empty() {
                            products.insert(id.to_string());
                        }
                    }
                }
                d.store.owned_listings = listings;
                d.store.owned_products = products;
                cx.notify();
            },
        );
    }
}

/// `formatCredits`.
pub(crate) fn format_credits(value: f64) -> String {
    format!("{}V", group_digits(value as i64))
}

/// `economyImageUrl(imageUrl, imageId, 256)`.
pub(crate) fn economy_image_url(listing: &Value, endpoint: &str) -> String {
    let url = s(Some(listing), "imageUrl");
    if !url.is_empty() {
        return image_url(url, 256, endpoint);
    }
    let id = s(Some(listing), "imageId");
    if id.is_empty() {
        String::new()
    } else {
        image_url(&format!("file/{id}/1"), 256, endpoint)
    }
}

/// `listingPrice`: the label and the VRC+ label.
pub(crate) fn listing_price(listing: &Value, cx: &gpui::App) -> (String, String) {
    let price = num(Some(listing), "priceTokens");
    if price <= 0. {
        return (t("economy.free", cx).to_string(), String::new());
    }
    let plus = match listing.get("vrcPlusDiscountPrice") {
        Some(Value::Number(n)) => n.as_f64().filter(|p| *p != price),
        _ => None,
    };
    (
        format_credits(price),
        plus.map(|p| {
            t_with(
                "economy.vrc_plus_price",
                &[("price", format_credits(p))],
                cx,
            )
            .to_string()
        })
        .unwrap_or_default(),
    )
}

/// `listingTerm`.
pub(crate) fn listing_term(listing: &Value, cx: &gpui::App) -> String {
    let duration = num(Some(listing), "duration");
    let kind = s(Some(listing), "durationType");
    if duration != 0. && !kind.is_empty() {
        let lower = kind.to_lowercase();
        let unit = lower.strip_suffix('s').unwrap_or(&lower);
        let shown = if matches!(unit, "day" | "week" | "month" | "year") {
            t_count(
                &format!("economy.duration.{unit}"),
                duration as i64,
                &[("count", duration.to_string())],
                cx,
            )
            .to_string()
        } else {
            format!("{} {}", duration, kind)
        };
        return t_with("economy.subscription_term", &[("duration", shown)], cx).to_string();
    }
    let listing_type = s(Some(listing), "listingType");
    if listing_type == "permanent" || listing_type.is_empty() {
        t("economy.permanent", cx).to_string()
    } else {
        listing_type.to_string()
    }
}

/// `StoreListingCard`.
pub(crate) fn listing_card(
    listing: &Value,
    owned: bool,
    endpoint: &str,
    cx: &gpui::App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let (price, plus) = listing_price(listing, cx);
    let image = economy_image_url(listing, endpoint);
    let name = [
        s(Some(listing), "displayName"),
        s(Some(listing), "listingId"),
        s(Some(listing), "id"),
    ]
    .into_iter()
    .find(|v| !v.is_empty())
    .unwrap_or("")
    .to_string();
    let description = s(Some(listing), "description").to_string();
    let xs = |el: gpui::Div| el.text_size(px(text::XS)).line_height(px(text::XS_LINE));
    let media = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(64.))
        .overflow_hidden()
        .rounded(radius_md())
        .bg(p.get("muted"))
        .child(if image.is_empty() {
            icon("image", 20., muted).into_any_element()
        } else {
            RemoteImage::new(image)
                .size_hint(64.)
                .rounded(radius_md().into())
                .into_any_element()
        });
    let emerald = gpui::rgb(0x34d399);
    let mut emerald_bg: gpui::Hsla = gpui::rgb(0x10b981).into();
    emerald_bg.a = 0.15;
    let price_row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(8.))
        .gap_y(px(4.))
        .mt_auto()
        .pt(px(4.))
        .child(
            div()
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .font_weight(FontWeight::MEDIUM)
                .child(price),
        )
        .when(!plus.is_empty(), |el| {
            el.child(xs(div()).text_color(muted).child(plus.clone()))
        })
        .when(owned, |el| {
            el.child(
                xs(div())
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .h(px(20.))
                    .px(px(8.))
                    .rounded_full()
                    .bg(emerald_bg)
                    .text_color(emerald)
                    .font_weight(FontWeight::MEDIUM)
                    .child(icon("check", 12., emerald.into()))
                    .child(t("economy.owned", cx)),
            )
        });
    div()
        .flex()
        .min_w_0()
        .gap(px(12.))
        .p(px(8.))
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .child(media)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(text::SM))
                        .line_height(px(text::SM_LINE))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name),
                )
                .child(
                    xs(div())
                        .truncate()
                        .text_color(muted)
                        .child(listing_term(listing, cx)),
                )
                .when(!description.is_empty(), |el| {
                    el.child(
                        xs(div())
                            .line_clamp(2)
                            .text_color(muted)
                            .child(description.clone()),
                    )
                })
                .child(price_row),
        )
        .into_any_element()
}

/// `WorldDialogTabPanels`' `store` tab: `EconomyStoreListings`.
pub(super) fn store_tab(
    d: &mut WorldDialog,
    this: &Entity<WorldDialog>,
    window: &mut Window,
    cx: &mut Context<WorldDialog>,
) -> AnyElement {
    if d.store.status == Status::Idle {
        d.load_store(cx);
    }
    let p = theme(cx).palette().clone();
    let endpoint = d.session.read(cx).endpoint.clone();
    let loading = d.store.status == Status::Loading;
    let refresh = {
        let this = this.clone();
        hint_tooltip(
            "world-store-refresh-tip",
            Button::new("world-store-refresh", "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("refresh-cw")
                .disabled(loading)
                .on_click(move |_, _, cx| {
                    this.update(cx, |d, cx| {
                        d.load_store(cx);
                        cx.notify();
                    })
                }),
            t("common.actions.refresh", cx),
        )
    };
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .text_color(p.get("muted-foreground"))
                .child(t("economy.store_read_only_hint", cx)),
        )
        .child(refresh);
    let body: AnyElement = match d.store.status {
        Status::Idle | Status::Loading => {
            loading_state("world-store-loading", "", EmptyVariant::Panel, cx).into_any_element()
        }
        Status::Error => empty_state(
            t("economy.store_failed_to_load", cx),
            Some(&d.store.error),
            EmptyVariant::Panel,
            cx,
        )
        .into_any_element(),
        Status::Ready if d.store.listings.is_empty() => {
            empty_state(t("economy.store_empty", cx), None, EmptyVariant::Panel, cx)
                .icon("store")
                .into_any_element()
        }
        Status::Ready => {
            // `grid-cols-1 sm:grid-cols-2`.
            let columns = if css(window.viewport_size().width) >= 640. {
                2
            } else {
                1
            };
            div()
                .grid()
                .grid_cols(columns)
                .gap(px(8.))
                .children(d.store.listings.iter().map(|listing| {
                    let listing_id = {
                        let id = s(Some(listing), "listingId");
                        if id.is_empty() {
                            s(Some(listing), "id")
                        } else {
                            id
                        }
                    };
                    let owned = (!listing_id.is_empty()
                        && d.store.owned_listings.contains(listing_id))
                        || strings(Some(listing), "productIds")
                            .iter()
                            .any(|id| d.store.owned_products.contains(id));
                    div()
                        .min_w_0()
                        .child(listing_card(listing, owned, &endpoint, cx))
                }))
                .into_any_element()
        }
    };
    entity_dialog_tab_content("world-dialog-store", window, cx)
        .child(
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .gap(px(8.))
                .child(header)
                .child(body),
        )
        .into_any_element()
}
