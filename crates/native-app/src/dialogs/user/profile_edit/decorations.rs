//! `useUserDialogProfileDecorations` and `ProfileDecorationSlotPicker`: the
//! account's icon frames, profile effects and nameplate effects as tiles,
//! one click equips one (or the first tile clears the slot), and the shared
//! pending key and background update of the background tab.
//!
//! The inventory is read when the editor opens (`refresh`); equipping and
//! unequipping send only on a tile click, and an equip shows at once and is
//! undone if it fails (the optimistic appearance override).

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Window};
use serde_json::{json, Value};
use vrcx_0_application::media::InventoryItemsCollectInput;
use vrcx_0_application::remote::ProfileDecorationEquipSlot;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::layout::EmptyVariant;
use vrcx_0_native_kit::page::{empty_state, loading_state};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::tile::{SelectableTile, TilePreview};

use super::super::parts;
use super::model::{apply_decoration_override, SLOTS};
use super::service::{self, Update};
use crate::entity::actions::{error_text, toast};
use crate::entity::json::response_json;
use crate::inventory::model::{
    is_equipped_decoration, resolve_decoration_mutation, resolve_decoration_preview_url,
    resolve_name, DecorationAction,
};
use crate::revisions::{self, Seen, Topic};
use crate::session::Session;

/// `UNEQUIP_PENDING_KEY`.
pub(super) const UNEQUIP_PENDING_KEY: &str = "unequip";

/// `ProfileDecorationsController`.
pub(super) struct Decorations {
    session: Entity<Session>,
    /// `itemsBySlot`.
    items: [Vec<Value>; 3],
    /// `isReady`.
    ready: bool,
    /// The first read failed: the pickers offer a retry.
    failed: bool,
    /// `pendingKey`: the tile (or background) whose request is out.
    pub pending: String,
    /// `appearanceOverrides`: `Some(Some(item))` an equip, `Some(None)` an
    /// unequip, by slot.
    overrides: [Option<Option<Value>>; 3],
    /// Items used, renamed or equipped elsewhere.
    seen: Seen,
    request: u64,
}

fn slot_enum(index: usize) -> ProfileDecorationEquipSlot {
    match index {
        0 => ProfileDecorationEquipSlot::IconFrame,
        1 => ProfileDecorationEquipSlot::ProfileEffect,
        _ => ProfileDecorationEquipSlot::NameplateEffect,
    }
}

impl Decorations {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            session,
            items: Default::default(),
            ready: false,
            failed: false,
            pending: String::new(),
            overrides: Default::default(),
            seen: Seen::new(Topic::Inventory),
            request: 0,
        };
        this.refresh(cx);
        this
    }

    pub fn ready(&self) -> bool {
        self.ready
    }

    /// Reads the inventory again when it changed elsewhere.
    pub fn reload_changed(&mut self, cx: &mut Context<Self>) {
        if self.seen.changed() {
            self.refresh(cx);
        }
    }

    /// `itemsBySlot` with the optimistic overrides applied
    /// (`displayedItemsBySlot`).
    pub fn displayed(&self, slot: usize) -> Vec<Value> {
        match &self.overrides[slot] {
            Some(over) => apply_decoration_override(&self.items[slot], SLOTS[slot], over.as_ref()),
            None => self.items[slot].clone(),
        }
    }

    /// `refresh`: `collectInventoryItems({ types, notFlags: ['ugc'],
    /// archived: false })`, grouped by slot.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.request += 1;
        let request = self.request;
        if std::mem::take(&mut self.failed) {
            cx.notify();
        }
        cx.spawn(async move |this, cx| {
            let result: Result<Vec<Value>, String> = backend
                .call_async(|h| async move {
                    let input: InventoryItemsCollectInput = serde_json::from_value(json!({
                        "types": SLOTS,
                        "notFlags": ["ugc"],
                        "archived": false,
                    }))
                    .map_err(|e| e.to_string())?;
                    let output = h
                        .media()
                        .collect_inventory_items(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(output.items.into_iter().map(|item| item.0).collect())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let _ = this.update(cx, |d, cx| {
                if d.request != request {
                    return;
                }
                match result {
                    Ok(rows) => {
                        let mut items: [Vec<Value>; 3] = Default::default();
                        for row in rows {
                            let kind = row.get("itemType").and_then(Value::as_str).unwrap_or("");
                            if let Some(slot) = SLOTS.iter().position(|s| *s == kind) {
                                items[slot].push(row);
                            }
                        }
                        d.items = items;
                        d.ready = true;
                        // The rows now say what is equipped.
                        if d.pending.is_empty() {
                            d.overrides = Default::default();
                        }
                    }
                    Err(message) => {
                        d.failed = !d.ready;
                        let title = error_text(&message, "dialog.inventory.failed_to_load", cx);
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `equipItem`: equips the decoration when it can be.
    pub fn equip(&mut self, item: Value, cx: &mut Context<Self>) {
        let user_id = self.session.read(cx).user_id.to_string();
        let Some(mutation) = resolve_decoration_mutation(&item, &user_id) else {
            return;
        };
        if mutation.action != DecorationAction::Equip {
            return;
        }
        let key = item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let slot = SLOTS
            .iter()
            .position(|s| Some(*s) == item.get("itemType").and_then(Value::as_str))
            .unwrap_or(0);
        self.run(key, slot, Some(item), Some(mutation.inventory_id), cx);
    }

    /// `unequipSlot`.
    pub fn unequip(&mut self, slot: usize, cx: &mut Context<Self>) {
        self.run(UNEQUIP_PENDING_KEY.to_string(), slot, None, None, cx);
    }

    /// `runMutation` for a decoration: shows the change, sends it, then
    /// refreshes the current user, or undoes the change on a failure.
    fn run(
        &mut self,
        key: String,
        slot: usize,
        item: Option<Value>,
        inventory_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.pending.is_empty() || self.session.read(cx).user_id.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.pending = key;
        let previous = self.overrides[slot].clone();
        self.overrides[slot] = Some(item);
        cx.notify();
        let equip = inventory_id.is_some();
        let session = self.session.clone();
        cx.spawn(async move |this, cx| {
            let result = parts::call(Some(backend.clone()), move |h| async move {
                let remote = h.vrchat_remote();
                let response = match inventory_id {
                    Some(id) => remote.equip_profile_decoration(id, slot_enum(slot)).await,
                    None => remote.unequip_profile_decoration(slot_enum(slot)).await,
                }
                .map_err(|e| e.to_string())?;
                response_json(&response, "").map(|_| ())
            })
            .await;
            if result.is_ok() {
                // `refreshCurrentUser`: the user's new decoration shows.
                let _ = backend
                    .call_async(|h| async move { h.refresh_current_user().await.ok() })
                    .await;
            }
            // Told to the app even when the editor was closed meanwhile.
            cx.update(|cx| {
                match &result {
                    Ok(()) => {
                        // The decoration fields are the profile endpoint's,
                        // and it leaves an empty slot out.
                        if !equip {
                            session.update(cx, |s, cx| {
                                if let Some(user) = s.current_user.as_object_mut() {
                                    user.insert(SLOTS[slot].into(), json!(""));
                                }
                                cx.notify();
                            });
                        }
                        service::refresh_appearance(&session, |_, _| {}, cx);
                        revisions::bump(Topic::Inventory, cx);
                        let key = if equip {
                            "dialog.inventory.equipped_success"
                        } else {
                            "dialog.inventory.unequipped_success"
                        };
                        toast(ToastKind::Success, t(key, cx), cx);
                    }
                    Err(message) => {
                        let title = error_text(
                            message,
                            "dialog.inventory.failed_to_update_profile_decoration",
                            cx,
                        );
                        toast(ToastKind::Error, title, cx);
                    }
                }
                let _ = this.update(cx, |d, cx| {
                    d.pending.clear();
                    match result {
                        Ok(()) => d.seen.mark(),
                        Err(_) => d.overrides[slot] = previous,
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    /// `updateBackground(key, params)`: the profile's background, then the
    /// profile and the current user are read again.
    pub fn update_background(&mut self, key: String, params: Value, cx: &mut Context<Self>) {
        if !self.pending.is_empty() || self.session.read(cx).user_id.is_empty() {
            return;
        }
        self.pending = key;
        cx.notify();
        let session = self.session.clone();
        let this = cx.weak_entity();
        service::update_profile(
            &session,
            Update {
                params,
                success_key: "dialog.inventory.profile_background_updated",
                fail_key: "dialog.inventory.failed_to_update_profile_background",
                refresh_user: true,
            },
            move |_, cx| {
                let _ = this.update(cx, |d, cx| {
                    d.pending.clear();
                    cx.notify();
                });
            },
            cx,
        );
    }
}

/// `ProfileDecorationSlotPicker`: the "none" tile, then one per item.
pub(super) fn slot_picker(
    decorations: &Entity<Decorations>,
    slot: usize,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let d = decorations.read(cx);
    if d.failed {
        let retry = decorations.clone();
        return empty_state(
            t("dialog.inventory.failed_to_load", cx),
            None,
            EmptyVariant::Bare,
            cx,
        )
        .min_h(px(192.))
        .child(
            Button::new("profile-decoration-retry", t("common.action.retry", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .on_click(move |_, _, cx| retry.update(cx, |d, cx| d.refresh(cx))),
        )
        .into_any_element();
    }
    if !d.ready() {
        return loading_state("profile-decoration-loading", "", EmptyVariant::Bare, cx)
            .min_h(px(192.))
            .into_any_element();
    }
    let items = d.displayed(slot);
    let pending = d.pending.clone();
    let busy = !pending.is_empty();
    let has_equipped = items.iter().any(is_equipped_decoration);
    let icon_frame = slot == 0;
    let nameplate = slot == 2;
    let wide = css(window.viewport_size().width) >= 640.;
    // `grid-cols-1 sm:grid-cols-2` for nameplates, `grid-cols-3
    // sm:grid-cols-4` otherwise.
    let columns = match (nameplate, wide) {
        (true, true) => 2,
        (true, false) => 1,
        (false, true) => 4,
        (false, false) => 3,
    };
    let aspect = if nameplate { 5. } else { 1. };
    // `surfaceClassName`: none for icon frames, `px-4 py-3` for nameplates,
    // `p-3` otherwise.
    let pad = move |surface: gpui::Div| match (icon_frame, nameplate) {
        (true, _) => surface,
        (_, true) => surface.px(px(16.)).py(px(12.)),
        _ => surface.p(px(12.)),
    };

    let mut tiles: Vec<AnyElement> = Vec::new();
    let none_target = decorations.clone();
    let mut none = SelectableTile::new(
        SharedString::from(format!("profile-decoration-{slot}-none")),
        t("dialog.gallery_select.none", cx),
        TilePreview::Icon("ban".into()),
    )
    .aspect(aspect)
    .current(!has_equipped)
    .busy(pending == UNEQUIP_PENDING_KEY)
    .inert(busy || !has_equipped)
    .surface(pad)
    .on_click(move |_, cx| none_target.update(cx, |d, cx| d.unequip(slot, cx)));
    if !icon_frame {
        none = none.cover();
    }
    tiles.push(none.into_any_element());
    for (index, item) in items.iter().enumerate() {
        let equipped = is_equipped_decoration(item);
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let target = decorations.clone();
        let picked = item.clone();
        let mut tile = SelectableTile::new(
            SharedString::from(format!("profile-decoration-{slot}-{index}")),
            resolve_name(item),
            TilePreview::Image(resolve_decoration_preview_url(item).into()),
        )
        .aspect(aspect)
        .current(equipped)
        .busy(pending == id)
        .inert(busy || equipped)
        .surface(pad)
        .on_click(move |_, cx| {
            let item = picked.clone();
            target.update(cx, |d, cx| d.equip(item, cx))
        });
        if !icon_frame {
            tile = tile.cover();
        }
        tiles.push(tile.into_any_element());
    }

    let grid = div().grid().grid_cols(columns).gap(px(8.)).children(tiles);
    let mut column = div().flex().flex_col().gap(px(12.)).child(grid);
    if items.is_empty() {
        let description = t("dialog.inventory.empty_description", cx);
        column = column.child(
            empty_state(
                t("dialog.inventory.empty_title", cx),
                Some(description.as_ref()),
                EmptyVariant::Bare,
                cx,
            )
            .icon("package")
            .min_h(px(128.)),
        );
    }
    column.into_any_element()
}
