//! The `tool-inventory` page (`InventoryPage.tsx`,
//! `useInventoryPageState.ts`): the signed-in user's emojis, stickers,
//! items and cosmetics, with upload (custom emojis and stickers), delete,
//! archive, bundle opening, profile decoration equipping and reward
//! redeeming.
//!
//! The tile and the virtual grid come from `gallery::tiles`, the emoji
//! settings and sprite image from `gallery::emoji`, the file helpers and
//! density from `gallery::model`. The bundle watch of the navigation menu
//! (`startInventoryBundleWatch`) also runs here and reports the unopened
//! count to the Tools page.

mod actions;
pub(crate) mod model;
mod tiles;
mod upload;
mod view;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, AnyWindowHandle, Context, Entity, ExternalPaths, FocusHandle,
    FontWeight, KeyDownEvent, Subscription, Window,
};
use serde_json::Value;
use vrcx_0_native_kit::components::{
    icon, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ToggleGroup, ToggleGroupVariant,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::overlay::{Align, Popover};
use vrcx_0_native_kit::page::{
    page_back_button, page_body, page_header, page_scaffold, page_title, page_toolbar,
    page_toolbar_row, toolbar_menu_trigger, toolbar_refresh_button,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use self::model::{scope_key, Category, Source, TabDef, UploadTarget};
use crate::entity::actions::navigate;
use crate::entity::table_prefs;
use crate::gallery::emoji::{EmojiSettingsForm, EmojiUploadSettings};
use crate::gallery::model::{is_vrc_plus, Density, ListRequests, DENSITY_OPTIONS};
use crate::gallery::tiles::TileGrid;
use crate::revisions::{self, Seen, Topic, Visit};
use crate::session::Session;

/// `STORAGE_KEYS.inventoryGridDensity` as the native app stores it.
const DENSITY_KEY: &str = "VRCX_nativeInventoryGridDensity";

pub struct InventoryPage {
    session: Entity<Session>,
    focus: FocusHandle,
    window: AnyWindowHandle,
    /// `activeCategory`.
    category: Category,
    /// `activeSubTabs`: the position of each category's tab.
    sub_tabs: [usize; 4],
    /// `rowsByScope`.
    rows: HashMap<String, Rc<Vec<Value>>>,
    /// `loadingByScope`: the scopes being loaded.
    loading: HashSet<String>,
    /// Which reply of each scope still counts.
    requests: HashMap<String, ListRequests>,
    /// The inventory or (for the custom emojis and stickers) the uploaded
    /// images changed somewhere else.
    inventory_seen: Seen,
    files_seen: Seen,
    /// The page was opened again: the game or the website may have added
    /// items.
    visit: Visit,
    /// `mutatingKey`.
    mutating: String,
    /// `profileDecorationMutationPending`.
    decoration_pending: bool,
    /// `uploadingTarget`.
    uploading: Option<UploadTarget>,
    /// A file is being read.
    upload_pending: bool,
    /// `clipboardPasting`.
    clipboard_pasting: bool,
    /// The emoji upload settings (`emojiAnimType` and the rest).
    emoji: EmojiUploadSettings,
    emoji_form: Entity<EmojiSettingsForm>,
    density: Density,
    /// One virtual grid per scope.
    grids: HashMap<String, TileGrid>,
    /// The grid area's width, to fit the density's column count.
    grid_width: Rc<Cell<f32>>,
    /// The sign-in the lists belong to: user id and endpoint.
    target: Option<(String, String)>,
    /// Which run of the bundle watch is current.
    watch_generation: u64,
    _subscriptions: Vec<Subscription>,
}

impl InventoryPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = cx.weak_entity();
        let emoji_form = cx.new(|cx| {
            EmojiSettingsForm::new(
                EmojiUploadSettings::default(),
                true,
                move |settings, cx| {
                    let _ = page.update(cx, |page, _| page.emoji = settings);
                },
                window,
                cx,
            )
        });
        let mut page = Self {
            requests: HashMap::new(),
            inventory_seen: Seen::new(Topic::Inventory),
            files_seen: Seen::new(Topic::Gallery),
            visit: Visit::preloaded(Duration::from_secs(60)),
            focus: cx.focus_handle(),
            window: window.window_handle(),
            category: Category::Emojis,
            sub_tabs: model::CATEGORY_ORDER.map(Category::initial_tab),
            rows: HashMap::new(),
            loading: HashSet::new(),
            mutating: String::new(),
            decoration_pending: false,
            uploading: None,
            upload_pending: false,
            clipboard_pasting: false,
            emoji: EmojiUploadSettings::default(),
            emoji_form,
            density: Density::default(),
            grids: HashMap::new(),
            grid_width: Rc::new(Cell::new(0.)),
            target: None,
            watch_generation: 0,
            _subscriptions: vec![cx.observe(&session, |page, _, cx| page.on_session(cx))],
            session,
        };
        table_prefs::read_saved_density(
            &page.session,
            DENSITY_KEY,
            cx,
            |page: &mut Self, density| page.density = density,
        );
        page.on_session(cx);
        page
    }

    /// The signed-in user and endpoint, once the session is ready.
    fn auth_target(&self, cx: &gpui::App) -> Option<(String, String)> {
        let s = self.session.read(cx);
        (s.ready() && !s.user_id.is_empty()).then(|| (s.user_id.to_string(), s.endpoint.clone()))
    }

    /// `isCurrentInventoryAuthTarget`: the lists still belong to the
    /// sign-in.
    pub(crate) fn is_current(&self, target: &(String, String), cx: &gpui::App) -> bool {
        self.auth_target(cx).as_ref() == Some(target)
    }

    /// `isVrcPlusSupporter`.
    pub(crate) fn is_supporter(&self, cx: &gpui::App) -> bool {
        is_vrc_plus(&self.session.read(cx).current_user)
    }

    fn on_session(&mut self, cx: &mut Context<Self>) {
        let target = self.auth_target(cx);
        if target != self.target {
            self.target = target;
            self.reset_for_target(cx);
        }
    }

    /// The shown tab again, keeping its rows while it loads.
    fn reload_current(&mut self, cx: &mut Context<Self>) {
        let tab = self.active_sub_tab();
        self.refresh_scope(self.category, tab, cx);
    }

    /// This page changed the inventory (`files`: also the uploaded images):
    /// the other screens are told.
    fn changed_here(&mut self, files: bool, cx: &mut Context<Self>) {
        // A change of another screen not yet read must not be lost.
        let stale_inventory = self.inventory_seen.changed();
        let stale_files = self.files_seen.changed();
        revisions::bump(Topic::Inventory, cx);
        if files {
            revisions::bump(Topic::Gallery, cx);
        }
        self.inventory_seen.mark();
        self.files_seen.mark();
        if stale_inventory || stale_files {
            self.reload_current(cx);
        }
    }

    /// The tab the active category shows.
    fn active_tab(&self) -> &'static TabDef {
        let tabs = self.category.tabs();
        &tabs[self.sub_tabs[self.category.index()].min(tabs.len() - 1)]
    }

    /// The position of the active category's tab.
    fn active_sub_tab(&self) -> usize {
        self.sub_tabs[self.category.index()].min(self.category.tabs().len() - 1)
    }

    /// `setActiveCategory`: the new tab loads.
    fn set_category(&mut self, category: Category, cx: &mut Context<Self>) {
        if self.category != category {
            self.category = category;
            let tab = self.active_sub_tab();
            self.refresh_scope(category, tab, cx);
            cx.notify();
        }
    }

    /// `setActiveSubTabs`: the new tab loads.
    fn set_sub_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        if tab < self.category.tabs().len() && self.sub_tabs[self.category.index()] != tab {
            self.sub_tabs[self.category.index()] = tab;
            self.refresh_scope(self.category, tab, cx);
            cx.notify();
        }
    }

    /// `GalleryGridDensityMenu`.
    fn density_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let density = self.density;
        let labels: Vec<_> = DENSITY_OPTIONS
            .iter()
            .map(|d| t(d.label_key(), cx))
            .collect();
        let heading = t("dialog.gallery_icons.grid_density", cx);
        Popover::new(
            "inventory-grid-density",
            toolbar_menu_trigger(
                "inventory-grid-density-trigger",
                "settings-2",
                t("common.actions.view_options", cx),
            ),
        )
        .align(Align::End)
        .width(288.)
        .content(move |_, _, cx| {
            let p = theme(cx).palette().clone();
            let page = page.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.get("foreground"))
                        .child(heading.clone()),
                )
                .child(
                    ToggleGroup::new("inventory-density", labels.clone())
                        .variant(ToggleGroupVariant::Outline)
                        .separators()
                        .selected(Some(density.index()))
                        .on_select(move |i, _, cx| {
                            if let Some(next) = DENSITY_OPTIONS.get(i) {
                                let next = *next;
                                let _ = page.update(cx, |page, cx| {
                                    table_prefs::set_density(
                                        &page.session,
                                        DENSITY_KEY,
                                        &mut page.density,
                                        next,
                                        cx,
                                    )
                                });
                            }
                        }),
                )
        })
        .into_any_element()
    }

    /// `ToolPageHeader`: back button, title, the upload badge and the
    /// density menu, refresh and redeem actions.
    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let back = page_back_button(
            "inventory-back",
            t("nav_tooltip.tools", cx),
            |_, window, cx| navigate("tools".to_string(), window, cx),
            cx,
        );
        let mut row = page_toolbar_row().items_center().child(back).child(
            page_header()
                .min_w_0()
                .p(px(0.))
                .child(page_title(t("view.tools.pictures.inventory", cx), cx)),
        );
        if let Some(target) = self.uploading {
            row = row.child(
                Badge::new(format!(
                    "{} {}",
                    t("message.upload.loading", cx),
                    target.key()
                ))
                .variant(BadgeVariant::Outline),
            );
        }
        let (category, tab) = (self.category, self.active_sub_tab());
        let key = scope_key(category, self.active_tab());
        let refresh = toolbar_refresh_button(
            "inventory-refresh",
            self.loading.contains(&key),
            self.target.is_none(),
            move |_, cx| {
                let _ = page.update(cx, |page, cx| page.refresh_scope(category, tab, cx));
            },
            cx,
        );
        let redeem = Button::new("inventory-redeem", t("dialog.gallery_icons.redeem", cx))
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon("gift")
            .disabled(self.mutating == "inventory:redeem")
            .on_click(cx.listener(|page, _, window, cx| page.redeem_reward(window, cx)));
        page_toolbar()
            .child(
                row.child(div().flex_1()).child(
                    div()
                        .flex()
                        .flex_none()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.))
                        .child(self.density_menu(cx))
                        .child(refresh)
                        .child(redeem),
                ),
            )
            .into_any_element()
    }

    /// `FileDropOverlay`: shown while files are dragged over the page.
    fn drop_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let label = t_with(
            "view.tools.file_drop.upload_to",
            &[("target", t(self.category.label_key(), cx).to_string())],
            cx,
        );
        div()
            .invisible()
            .group_drag_over::<ExternalPaths>("inventory-page", |style| style.visible())
            .absolute()
            .inset_0()
            .flex()
            .p(px(12.))
            .bg(p.alpha("background", 85.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .rounded(px(12.))
                    .border_2()
                    .border_dashed()
                    .border_color(p.alpha("foreground", 25.))
                    .text_color(p.get("foreground"))
                    .child(icon("image", 32., p.get("muted-foreground")))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label),
                    ),
            )
            .into_any_element()
    }
}

impl Render for InventoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The page's effect: the bundles it lists are seen.
        model::mark_bundles_seen();
        let inventory = self.inventory_seen.changed();
        let files = self.files_seen.changed() && self.active_tab().source == Source::File;
        let reopened = self.visit.reopened()
            && !self
                .loading
                .contains(&scope_key(self.category, self.active_tab()));
        if inventory || files || reopened {
            self.reload_current(cx);
        }
        if reopened {
            self.refresh_bundles(cx);
        }
        let header = self.header(cx);
        let tabs = self.tabs_section(window, cx);
        let enabled = self.intake_enabled();
        let overlay = enabled.then(|| self.drop_overlay(cx));
        div()
            .id("inventory-page")
            .group("inventory-page")
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|page, _, window, cx| window.focus(&page.focus, cx)),
            )
            .on_key_down(cx.listener(move |page, event: &KeyDownEvent, _, cx| {
                // `useImagePasteShortcut`.
                if event.keystroke.key == "v" && event.keystroke.modifiers.control && enabled {
                    if let Some(target) = page.active_tab().upload_target {
                        page.paste_upload(target, cx);
                    }
                }
            }))
            .on_drop(cx.listener(|page, paths: &ExternalPaths, _, cx| {
                page.drop_upload(paths.paths().to_vec(), cx);
            }))
            .child(
                page_scaffold(false)
                    .child(header)
                    .child(page_body().child(tabs)),
            )
            .children(overlay)
    }
}
