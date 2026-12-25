//! The Settings page (`SettingsPage.tsx`): the title and search box, the
//! restart-pending notice, the vertical tab strip and the active tab, or
//! the search results while a query is typed.
//!
//! # Adding a tab (the contract)
//!
//! Every tab has its own file `settings/<tab>.rs` (`system`, `interface`,
//! `social`, `notifications`, `vr`, `media`, `ai`, `integrations`,
//! `advanced`; the ids of [`manifest::TABS`]). It is already declared and
//! wired below, so **porting a tab means editing only its own file**. The
//! file provides exactly one function:
//!
//! ```ignore
//! pub fn view(env: &TabEnv, window: &mut Window, cx: &mut App) -> AnyView
//! ```
//!
//! It runs once, the first time the tab is shown, and the page keeps the
//! returned view alive afterwards (the TSX's `keepMounted`), so keep field
//! states (`fields::text_state`, `number_state`) and subscriptions in a
//! struct that implements `Render`:
//!
//! ```ignore
//! pub fn view(env: &TabEnv, window: &mut Window, cx: &mut App) -> AnyView {
//!     cx.new(|cx| SystemTab::new(env.clone(), window, cx)).into()
//! }
//! impl SystemTab {
//!     fn new(env: TabEnv, window: &mut Window, cx: &mut Context<Self>) -> Self {
//!         env.watch(cx); // re-render when a preference changes
//!         Self { prefs: env.prefs.clone(), .. }
//!     }
//! }
//! impl Render for SystemTab {
//!     fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
//!         fields::tab_page("settings-system", [
//!             fields::card("system.startup", t("...", cx), cx)
//!                 .row(fields::switch_row(&self.prefs, "system.startup.start-minimized",
//!                     t("...", cx), "isStartAsMinimizedState", cx))
//!                 .into_any_element(),
//!         ])
//!     }
//! }
//! ```
//!
//! What a tab uses:
//!
//! - [`TabEnv`]: the session and [`state::Prefs`] (typed preference
//!   read/write with the TSX's config keys and formats; defaults and config
//!   keys of every preference are in `prefs_table.rs`).
//! - [`fields`]: `card`, `Row`, `switch_row`, `select_row`, `segmented_row`,
//!   `number_row`, `text_row`, `slider_row`, `button_row`, `multi_toggle_row`,
//!   `section_heading`, `description`, `restart_badge`, `tab_page`.
//! - [`manifest`]: every setting's id, card, label key, dependency and restart
//!   flag. A setting that is missing from a tab's cards is still searchable,
//!   so give each manifest entry a row with its `setting_id`.
//! - `state::mark_restart_pending(cx)` after changing a setting whose manifest
//!   entry has `requires_restart`.
//! - Dialogs open through `crate::dialogs::host::open` (see `interface.rs`'s
//!   table-limits dialog).
//!
//! `interface.rs` is the reference tab. An unknown tab id shows
//! [`placeholder_view`].

mod advanced;
pub mod advanced_ops;
mod ai;
pub mod fields;
mod integrations;
mod integrations_api;
pub(crate) mod interface;
pub mod manifest;
mod manifest_data;
mod media;
mod notifications;
mod prefs_table;
mod social;
pub mod state;
mod system;
pub mod system_storage;
mod vr;

use std::time::Duration;

use gpui::{
    div, prelude::*, AnyElement, AnyView, App, Context, ElementId, Entity, FontWeight, Render,
    SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::page::{
    page_description, page_header, page_scaffold, page_title, toolbar_search_state, ToolbarSearch,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use crate::session::Session;
use state::Prefs;

/// What every tab view gets: the session and the typed preferences.
#[derive(Clone)]
pub struct TabEnv {
    pub session: Entity<Session>,
    pub prefs: Prefs,
}

impl TabEnv {
    /// Re-renders `view` whenever the session changes (a preference was
    /// written, the roster moved...). Call once from the view's `new`.
    pub fn watch<V: 'static>(&self, cx: &mut Context<V>) {
        cx.observe(&self.session, |_, _, cx| cx.notify()).detach();
    }
}

/// The body shown for an unknown tab id (every manifest tab has a view).
struct Placeholder {
    tab: &'static str,
}

impl Render for Placeholder {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = manifest::tab_label_key(self.tab)
            .map(|k| t(k, cx).to_string())
            .unwrap_or_else(|| self.tab.to_string());
        div()
            .p(px(16.))
            .text_size(px(text::SM))
            .text_color(theme(cx).palette().get("muted-foreground"))
            .child(format!("{label}: not ported yet"))
    }
}

/// The placeholder body for tab `tab` (what the stub tab files return).
pub fn placeholder_view(tab: &'static str, cx: &mut App) -> AnyView {
    cx.new(|_| Placeholder { tab }).into()
}

/// The tab view for manifest tab id `id`: one line per tab, each calling
/// that tab file's `view`. A tab file is edited in place; this table is not.
fn build_tab(id: &str, env: &TabEnv, window: &mut Window, cx: &mut App) -> AnyView {
    match id {
        "system" => system::view(env, window, cx),
        "interface" => interface::view(env, window, cx),
        "social" => social::view(env, window, cx),
        "notifications" => notifications::view(env, window, cx),
        "vr" => vr::view(env, window, cx),
        "media" => media::view(env, window, cx),
        "ai" => ai::view(env, window, cx),
        "integrations" => integrations::view(env, window, cx),
        "advanced" => advanced::view(env, window, cx),
        _ => placeholder_view("system", cx),
    }
}

/// `SETTINGS_TAB_ICONS`.
fn tab_icon(id: &str) -> &'static str {
    match id {
        "system" => "monitor",
        "interface" => "palette",
        "social" => "users",
        "ai" => "bot",
        "notifications" => "bell",
        "vr" => "rectangle-goggles",
        "media" => "image",
        "integrations" => "plug",
        "advanced" => "terminal",
        _ => "settings",
    }
}

/// How long a setting opened from search or a deep link stays outlined.
const HIGHLIGHT_FOR: Duration = Duration::from_secs(3);

pub struct SettingsPage {
    env: TabEnv,
    /// Index into [`manifest::TABS`] (`shell.activeSettingsTab`).
    active: usize,
    /// Tab views, created the first time each tab is shown.
    views: Vec<Option<AnyView>>,
    search: Entity<InputState>,
    /// The language the search placeholder was set in.
    locale: &'static str,
    query: String,
    results: Vec<manifest::Entry>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = vrcx_0_native_kit::i18n::current_locale(cx);
        let search =
            toolbar_search_state(Some(&t("view.settings.search.placeholder", cx)), window, cx);
        let subscriptions = vec![
            cx.subscribe_in(
                &search,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let text = input.read(cx).value().to_string();
                        this.set_query(text, cx);
                    }
                    InputEvent::PressEnter { .. } if !input.read(cx).is_composing() => {
                        if let Some(first) = this.results.first().copied() {
                            this.open_setting(first, window, cx);
                        }
                    }
                    _ => {}
                },
            ),
            cx.observe(&session, |_, _, cx| cx.notify()),
        ];
        Self {
            env: TabEnv {
                prefs: Prefs::new(session.clone()),
                session,
            },
            active: 0,
            views: (0..manifest::TABS.len()).map(|_| None).collect(),
            search,
            locale,
            query: String::new(),
            results: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.results = manifest::search(&query, cx);
        self.query = query;
        cx.notify();
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.set_query(String::new(), cx);
    }

    /// Shows tab `id` (a manifest tab id).
    pub fn show_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(ix) = manifest::TABS.iter().position(|(tab, _)| *tab == id) {
            self.active = ix;
            cx.notify();
        }
    }

    /// `openSetting` / `useSettingDeepLink`: clears the search, shows the
    /// setting's tab, opens its card, and scrolls to its row and outlines it
    /// for a few seconds.
    pub fn open_setting(
        &mut self,
        entry: manifest::Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_search(window, cx);
        self.show_tab(entry.tab, cx);
        state::set_card_open(entry.card_id, true, cx);
        let id = entry.id.to_string();
        state::set_highlight(Some(id.clone()), cx);
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(HIGHLIGHT_FOR).await;
            cx.update(|cx| {
                if state::highlighted(cx).as_deref() == Some(id.as_str()) {
                    state::set_highlight(None, cx);
                    cx.refresh_windows();
                }
            });
        })
        .detach();
    }

    /// `open_setting` by manifest id (a deep link). Unknown ids are ignored.
    pub fn open_setting_id(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = manifest::entry(id).and_then(manifest::resolve) {
            self.open_setting(entry, window, cx);
        }
    }

    fn tab_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let dark = theme(cx).is_dark();
        let searching = !self.query.trim().is_empty();
        let items = manifest::TABS
            .iter()
            .enumerate()
            .map(|(ix, (id, label_key))| {
                let active = ix == self.active && !searching;
                let id = *id;
                div()
                    .id(ElementId::from(SharedString::from(format!(
                        "settings-tab-{id}"
                    ))))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(30.))
                    .px(px(12.))
                    .rounded(radius_md())
                    .cursor_pointer()
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if active {
                        p.get("foreground")
                    } else {
                        p.get("muted-foreground")
                    })
                    .when(active, |d| {
                        d.bg(if dark {
                            p.get("input")
                        } else {
                            p.get("background")
                        })
                    })
                    .when(!active, |d| d.hover(|s| s.text_color(p.get("foreground"))))
                    .child(icon(
                        tab_icon(id),
                        16.,
                        if active {
                            p.get("foreground")
                        } else {
                            p.get("muted-foreground")
                        },
                    ))
                    .child(t(label_key, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.clear_search(window, cx);
                        this.active = ix;
                        cx.notify();
                    }))
            });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .self_start()
            .w(px(176.))
            .gap(px(2.))
            .p(px(2.))
            .rounded(radius_lg())
            .bg(p.get("state-pressed-surface"))
            .children(items)
            .into_any_element()
    }

    /// `RestartPendingNotice`.
    fn restart_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !state::restart_pending(cx) {
            return None;
        }
        let p = theme(cx).palette().clone();
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .mb(px(8.))
                .px(px(10.))
                .py(px(8.))
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.get("card"))
                .text_size(px(text::SM))
                .child(icon("rotate-cw", 16., p.get("foreground")))
                .child(
                    div()
                        .flex_1()
                        .text_color(p.get("muted-foreground"))
                        .child(t("view.settings.restart_pending.description", cx)),
                )
                .child(
                    Button::new(
                        "settings-restart-now",
                        t("view.settings.restart_pending.restart_now", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(|_, _, cx| cx.restart()),
                )
                .into_any_element(),
        )
    }

    /// `SettingsSearchResults`.
    fn search_results(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        if self.results.is_empty() {
            return div()
                .px(px(12.))
                .py(px(24.))
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(t("view.settings.search.no_results", cx))
                .into_any_element();
        }
        let rows = self.results.iter().map(|entry| {
            let entry = *entry;
            let tab = manifest::tab_label_key(entry.tab)
                .map(|k| t(k, cx).to_string())
                .unwrap_or_else(|| entry.tab.to_string());
            let card = manifest::card(entry.card_id)
                .map(|c| t(c.title_key, cx).to_string())
                .unwrap_or_default();
            let blocking = self
                .env
                .prefs
                .blocking_ancestor(&entry, cx)
                .map(|parent| t(parent.label_key, cx).to_string());
            div()
                .id(ElementId::from(SharedString::from(format!(
                    "result-{}",
                    entry.id
                ))))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(2.))
                .w_full()
                .px(px(12.))
                .py(px(8.))
                .rounded(radius_md())
                .cursor_pointer()
                .hover(|s| s.bg(p.get("accent")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_setting(entry, window, cx);
                }))
                .child(
                    div().text_size(px(text::SM)).child(
                        div()
                            .flex()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_color(p.get("muted-foreground"))
                                    .child(format!("{tab} · {card} · ")),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(t(entry.label_key, cx)),
                            ),
                    ),
                )
                .children(blocking.map(|name| {
                    div()
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(t_with(
                            "view.settings.field.requires_parent",
                            &[("name", name)],
                            cx,
                        ))
                }))
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .max_w(px(fields::TAB_MAX_WIDTH))
            .child(
                ScrollArea::new("settings-search-results")
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .pb(px(16.))
                            .children(rows),
                    ),
            )
            .into_any_element()
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if fields::locale_changed(&mut self.locale, cx) {
            let text = t("view.settings.search.placeholder", cx);
            self.search
                .update(cx, |s, cx| s.set_placeholder(text, window, cx));
        }
        // `?tab=` / `?setting=` (`navigate_with("settings", ..)`), read once.
        if let Some(params) = crate::route_params::take("settings", cx) {
            if let Some(id) = params.get("setting").filter(|v| !v.is_empty()) {
                self.open_setting_id(id, window, cx);
            } else if let Some(tab) = params.get("tab").filter(|v| !v.is_empty()) {
                self.show_tab(tab, cx);
            }
        }
        let searching = !self.query.trim().is_empty();
        let body = if searching {
            self.search_results(cx)
        } else {
            let active = self.active;
            let id = manifest::TABS[active].0;
            let env = &self.env;
            let view = self.views[active]
                .get_or_insert_with(|| build_tab(id, env, window, cx))
                .clone();
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(view)
                .into_any_element()
        };
        page_scaffold(false)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_start()
                    .justify_between()
                    .gap(px(16.))
                    .child(
                        page_header()
                            .child(page_title(t("view.settings.header", cx), cx))
                            .child(page_description(t("view.settings.subtitle", cx), cx)),
                    )
                    .child(div().mt(px(6.)).child(
                        ToolbarSearch::new("settings-search", &self.search).on_clear({
                            let page = cx.entity().downgrade();
                            move |_, cx| {
                                let _ =
                                    page.update(cx, |this, cx| this.set_query(String::new(), cx));
                            }
                        }),
                    )),
            )
            .children(self.restart_notice(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(16.))
                    .child(self.tab_strip(cx))
                    .child(body),
            )
    }
}
