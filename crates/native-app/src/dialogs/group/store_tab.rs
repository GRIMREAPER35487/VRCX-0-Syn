//! The group dialog's `store` tab: `EconomyStoreListings` (`storeId`'s
//! listings, read only) and its `StoreListingCard`, with
//! `useOwnedEconomyItems` marking what the current user owns. Only GET
//! requests: nothing is bought here. The world dialog's Store tab
//! (`dialogs/world/store_tab.rs`) is the same component; its module is
//! private to `world`, so the helpers are repeated here.

use std::collections::HashSet;

use gpui::{div, prelude::*, AnyElement, Context, Entity, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{empty_state, loading_state};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{text, theme};

use super::{b, response_json, s, strings, GroupDialog};
use crate::dialogs::world::store_tab::listing_card;

/// `LoadState['status']`, with `Idle` before the first request.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Status {
    #[default]
    Idle,
    Loading,
    Ready,
    Error,
}

/// `EconomyStoreListings`' state and `useOwnedEconomyItems`' result.
#[derive(Default)]
pub(super) struct StoreState {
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

impl GroupDialog {
    /// `vrchatEconomyRepository.getStoreListings({ storeId })`, then
    /// `useOwnedEconomyItems`.
    pub(super) fn load_store(&mut self, cx: &mut Context<Self>) {
        let store_id = s(self.group.as_ref(), "storeId").to_string();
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

/// `GroupDialogTabPanels`' `store` tab: `EconomyStoreListings`.
pub(super) fn store_tab(
    d: &mut GroupDialog,
    this: &Entity<GroupDialog>,
    window: &mut Window,
    cx: &mut Context<GroupDialog>,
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
            "group-store-refresh-tip",
            Button::new("group-store-refresh", "")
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
            loading_state("group-store-loading", "", EmptyVariant::Panel, cx).into_any_element()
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
    entity_dialog_tab_content("group-dialog-store", window, cx)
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
