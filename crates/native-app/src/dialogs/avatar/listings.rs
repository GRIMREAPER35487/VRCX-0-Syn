//! `AvatarDialogListings`: the avatar's store listings with an "owned"
//! marker (`useOwnedEconomyItems`), and a link to the avatar's page.

use std::collections::HashSet;

use gpui::{div, prelude::*, AnyElement, App, Context, FontWeight};
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::entity_dialog::EntityInfoBlock;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, theme};

use super::{s, AvatarDialog};
use crate::dialogs::world::store_tab::{economy_image_url, listing_price, listing_term};

/// `PURCHASE_PAGE_SIZE` and `MAX_PAGES` of `getPurchases`.
const PURCHASE_PAGE_SIZE: i32 = 50;
const MAX_PAGES: i32 = 40;

/// `useOwnedEconomyItems`' result.
#[derive(Default)]
pub(super) struct Owned {
    listings: HashSet<String>,
    products: HashSet<String>,
}

/// `ownedFromPurchases`: the active purchases `buyer` made.
pub(super) fn owned_from_purchases(purchases: &[Value], buyer: &str) -> Owned {
    let mut owned = Owned::default();
    for purchase in purchases {
        let active = purchase
            .get("purchaseActive")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !active || s(Some(purchase), "buyerId") != buyer {
            continue;
        }
        let listing = s(Some(purchase), "listingId");
        if !listing.is_empty() {
            owned.listings.insert(listing.to_string());
        }
        for product in purchase
            .get("products")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let id = s(Some(product), "id");
            if !id.is_empty() {
                owned.products.insert(id.to_string());
            }
        }
    }
    owned
}

/// `firstArray(avatar.publishedListings, avatar.listings)`, its records.
pub(super) fn listings_of(avatar: Option<&Value>) -> Vec<Value> {
    ["publishedListings", "listings"]
        .into_iter()
        .find_map(|key| avatar.and_then(|a| a.get(key)).and_then(Value::as_array))
        .map(|a| a.iter().filter(|v| v.is_object()).cloned().collect())
        .unwrap_or_default()
}

/// The id a listing is known by (`listing.listingId || listing.id`).
fn listing_id(listing: &Value) -> &str {
    match s(Some(listing), "listingId") {
        "" => s(Some(listing), "id"),
        id => id,
    }
}

/// `isOwned` for one listing.
fn is_owned(owned: &Owned, listing: &Value, product_id: &str) -> bool {
    let id = listing_id(listing);
    (!id.is_empty() && owned.listings.contains(id))
        || (!product_id.is_empty() && owned.products.contains(product_id))
}

impl AvatarDialog {
    /// `useOwnedEconomyItems(listings.length > 0)`: the signed-in user's
    /// purchases, read once per loaded profile that has listings.
    pub(super) fn load_owned(&mut self, cx: &mut Context<Self>) {
        let buyer = self.current_user_id(cx);
        if buyer.is_empty() || listings_of(self.avatar.as_ref()).is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let wanted = self.avatar_id.clone();
        let user = buyer.clone();
        cx.spawn(async move |this, cx| {
            let purchases = backend
                .call_async(move |h| async move {
                    let mut purchases: Vec<Value> = Vec::new();
                    for page in 0..MAX_PAGES {
                        let response = h
                            .vrchat_remote()
                            .economy_purchases(
                                user.clone(),
                                PURCHASE_PAGE_SIZE,
                                page * PURCHASE_PAGE_SIZE,
                            )
                            .await
                            .ok()?;
                        if !(200..300).contains(&response.status) {
                            return None;
                        }
                        let json: Value = serde_json::from_str(&response.data).ok()?;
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
                })
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                if d.avatar_id != wanted {
                    return;
                }
                d.owned = owned_from_purchases(&purchases.unwrap_or_default(), &buyer);
                cx.notify();
            });
        })
        .detach();
    }
}

/// `AvatarDialogListings`: `None` without listings. `avatar_url` is the
/// avatar's page (`vrchatAvatarUrl`).
pub(super) fn listings_block(
    d: &AvatarDialog,
    avatar_url: &str,
    cx: &App,
) -> Option<EntityInfoBlock> {
    let listings = listings_of(d.avatar.as_ref());
    if listings.is_empty() {
        return None;
    }
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let endpoint = d.session.read(cx).endpoint.clone();
    let product_id = s(d.avatar.as_ref(), "productId").to_string();
    let rows = listings.iter().map(|listing| {
        let image = economy_image_url(listing, &endpoint);
        let (price, plus) = listing_price(listing, cx);
        let owned = is_owned(&d.owned, listing, &product_id);
        let name = match s(Some(listing), "displayName") {
            "" => listing_id(listing),
            name => name,
        }
        .to_string();
        let description = s(Some(listing), "description").to_string();
        let emerald = gpui::rgb(0x34d399);
        let mut emerald_bg: gpui::Hsla = gpui::rgb(0x10b981).into();
        emerald_bg.a = 0.15;
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(12.))
            .p(px(8.))
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(56.))
                    .overflow_hidden()
                    .rounded(radius_md())
                    .bg(p.get("muted"))
                    .child(if image.is_empty() {
                        icon("image", 20., muted).into_any_element()
                    } else {
                        RemoteImage::new(image)
                            .size_hint(56.)
                            .rounded(radius_md().into())
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(name),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.get("content-tertiary"))
                            .child(listing_term(listing, cx)),
                    )
                    .when(!description.is_empty(), |el| {
                        el.child(
                            div()
                                .line_clamp(2)
                                .text_size(px(12.))
                                .text_color(muted)
                                .child(description.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .items_end()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(p.get("content-secondary"))
                            .child(price),
                    )
                    .when(!plus.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.get("content-tertiary"))
                                .child(plus.clone()),
                        )
                    })
                    .when(owned, |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .h(px(20.))
                                .px(px(8.))
                                .rounded_full()
                                .bg(emerald_bg)
                                .text_size(px(12.))
                                .text_color(emerald)
                                .font_weight(FontWeight::MEDIUM)
                                .child(icon("check", 12., emerald.into()))
                                .child(t("economy.owned", cx)),
                        )
                    }),
            )
            .into_any_element()
    });
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(rows.collect::<Vec<AnyElement>>());
    if !avatar_url.is_empty() {
        let url = avatar_url.to_string();
        body = body.child(
            div().flex().justify_end().child(
                Button::new(
                    "avatar-dialog-listings-website",
                    t("common.actions.view_on_website", cx),
                )
                .icon("external-link")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| cx.open_url(&url)),
            ),
        );
    }
    Some(
        EntityInfoBlock::new(
            "avatar-dialog-listings",
            t("dialog.avatar.info.listings", cx),
        )
        .full()
        .value_element(body),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn owned_counts_active_purchases_of_the_buyer() {
        let purchases = vec![
            json!({"purchaseActive": true, "buyerId": "usr_me", "listingId": "l1",
                   "products": [{"id": "p1"}]}),
            json!({"purchaseActive": false, "buyerId": "usr_me", "listingId": "l2"}),
            json!({"purchaseActive": true, "buyerId": "usr_other", "listingId": "l3"}),
        ];
        let owned = owned_from_purchases(&purchases, "usr_me");
        assert!(owned.listings.contains("l1"));
        assert!(!owned.listings.contains("l2"));
        assert!(!owned.listings.contains("l3"));
        assert!(owned.products.contains("p1"));
    }

    #[test]
    fn listing_is_owned_by_id_or_product() {
        let owned = owned_from_purchases(
            &[
                json!({"purchaseActive": true, "buyerId": "u", "listingId": "l1",
                     "products": [{"id": "p1"}]}),
            ],
            "u",
        );
        assert!(is_owned(&owned, &json!({"listingId": "l1"}), ""));
        assert!(is_owned(&owned, &json!({"id": "l1"}), ""));
        assert!(is_owned(&owned, &json!({"id": "other"}), "p1"));
        assert!(!is_owned(&owned, &json!({"id": "other"}), ""));
    }

    #[test]
    fn listings_prefer_published_listings() {
        let avatar = json!({"publishedListings": [{"id": "a"}], "listings": [{"id": "b"}]});
        assert_eq!(listings_of(Some(&avatar))[0]["id"], "a");
        let avatar = json!({"listings": [{"id": "b"}, 3]});
        assert_eq!(listings_of(Some(&avatar)).len(), 1);
        assert!(listings_of(None).is_empty());
    }
}
