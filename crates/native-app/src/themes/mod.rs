//! The `themes` page (`ThemesPage.tsx` and `useThemesController.ts`): the
//! theme source (default, background image, community theme), the accent
//! colour, custom CSS, the community theme catalog and the background
//! image settings.
//!
//! Appearance reads and writes the same config as the WebView app
//! (`ThemeMode`, `VRCX_themeColor`, the community theme and background
//! image state in the host). [`apply`] draws it: the accent colour, a
//! community theme's and the custom CSS's colour variables (through
//! [`css`]) and the background image with its scrim become palette
//! overrides in the kit, and the image itself a layer behind the shell
//! ([`background_layer`]). The same CSS also sets the radius scale, the
//! size hooks and the UI font, evaluates `calc()` and `@media`, maps rules
//! on the app's named surfaces, and filters, crossfades and (for surfaces
//! that ask for a backdrop blur, [`frosted_backdrop`]) blurs the wallpaper;
//! see [`apply`], [`css`] and [`wallpaper`].
//!
//! The community catalog and its download counts are fetched like
//! `loadCatalog` / `loadCommunityThemeStats`. Install, update, update all
//! and the install report run from the page's buttons only; the update
//! available toast lives in [`update`]. The local theme preview is part of dev builds only
//! (`isDevToolsBuild`), which this app is not.

pub mod apply;
mod background;
mod community;
mod css;
mod detail;
mod logic;
pub(crate) use logic::{PROFILE_BACKGROUND_ASSET_URL, PROFILE_BACKGROUND_FILES};
pub mod update;
mod view;
pub mod wallpaper;

pub use apply::{background_layer, frost_layer, main_content_background_layer, surface};

use std::time::Duration;

use gpui::{div, prelude::*, AnyElement, Context, Entity, FocusHandle, Subscription, Window};
use gpui_component::input::{InputState, TextareaState};
use vrcx_0_application::profile::{
    BackgroundImageMode, BackgroundImageProjection, CommunityThemeConfigureInput,
    CommunityThemeInstallMetadata, CommunityThemeManifest, CommunityThemeProjection,
    CommunityThemeStatsById, CommunityThemeStatsEntry,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::input_state;
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::page::{
    on_search_commit, page_body, page_header, page_scaffold, page_title, toolbar_search_state,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;

use self::logic::{
    controls_accent, controls_theme_mode, editor_follows_saved, normalize_custom_theme_color,
    normalize_theme_color, resolve_active_source, ThemeFilter, ThemeSource,
    DEFAULT_CUSTOM_THEME_COLOR,
};
use crate::backend::Backend;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::revisions::Visit;
use crate::session::Session;
use crate::settings::fields::locale_changed;

const CONFIG_THEME_MODE: &str = "ThemeMode";
const CONFIG_THEME_COLOR: &str = "VRCX_themeColor";
const CONFIG_ACCENT_OVERRIDE: &str = "VRCX_communityThemeAccentOverride";
const CONFIG_SCRIM: &str = "backgroundImageScrim";
const CONFIG_DECORATION: &str = "backgroundImageDecorationUrl";

pub struct ThemesPage {
    session: Entity<Session>,
    focus: FocusHandle,
    /// The first render loads everything (the page is built at startup but
    /// only drawn when opened).
    started: bool,
    // ---- Appearance
    theme_mode: String,
    theme_color: String,
    accent_override: bool,
    hex: Entity<InputState>,
    selected_source: ThemeSource,
    // ---- Community themes
    catalog: Vec<CommunityThemeManifest>,
    stats: CommunityThemeStatsById,
    projection: Option<CommunityThemeProjection>,
    loading: bool,
    error: Option<String>,
    filter: ThemeFilter,
    search: Entity<InputState>,
    query: String,
    // ---- Custom CSS
    css_open: bool,
    css: Entity<TextareaState>,
    // ---- Background image
    bg: Option<BackgroundImageProjection>,
    bg_loading: bool,
    scrim: String,
    decoration_url: String,
    rotation: Entity<InputState>,
    rotation_custom: bool,
    // ---- Following changes
    /// The host revisions already asked for.
    community_asked: u64,
    background_asked: u64,
    /// The catalog is published elsewhere.
    visit: Visit,
    /// The language the placeholders were set in.
    locale: &'static str,
    _subs: Vec<Subscription>,
}

impl ThemesPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hex = input_state("", DEFAULT_CUSTOM_THEME_COLOR, window, cx);
        let placeholder = t("view.community_themes.search_placeholder", cx).to_string();
        let search = toolbar_search_state(Some(&placeholder), window, cx);
        let rotation = input_state("", "", window, cx);
        let override_placeholder = t("view.community_themes.override.placeholder", cx).to_string();
        let css = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(override_placeholder)
                .auto_grow(10, 16)
        });
        let subs = vec![
            on_search_commit(&hex, true, window, cx, |page, text, window, cx| {
                page.commit_custom_color(&text, window, cx)
            }),
            on_search_commit(&search, false, window, cx, |page, text, _, cx| {
                if page.query != text {
                    page.query = text;
                    cx.notify();
                }
            }),
            on_search_commit(&rotation, true, window, cx, |page, text, window, cx| {
                page.commit_rotation(&text, window, cx)
            }),
            cx.observe(&css, |_, _, cx| cx.notify()),
            cx.observe_in(&session, window, |page, _, window, cx| {
                page.follow_session_projection(window, cx);
                cx.notify();
            }),
        ];
        Self {
            session,
            focus: cx.focus_handle(),
            started: false,
            theme_mode: "system".into(),
            theme_color: "default".into(),
            accent_override: false,
            hex,
            selected_source: ThemeSource::BuiltIn,
            catalog: Vec::new(),
            stats: CommunityThemeStatsById::new(),
            projection: None,
            loading: false,
            error: None,
            filter: ThemeFilter::All,
            search,
            query: String::new(),
            css_open: false,
            css,
            bg: None,
            bg_loading: false,
            scrim: "balanced".into(),
            decoration_url: String::new(),
            rotation,
            rotation_custom: false,
            community_asked: 0,
            background_asked: 0,
            visit: Visit::new(Duration::from_secs(600)),
            locale: vrcx_0_native_kit::i18n::current_locale(cx),
            _subs: subs,
        }
    }

    // ------------------------------------------------------------ State

    /// The backend, with the page marked loading and its error cleared; the
    /// start of every host request that shows progress.
    fn begin_request(&mut self, cx: &mut Context<Self>) -> Option<Backend> {
        let backend = self.session.read(cx).backend.clone()?;
        self.loading = true;
        self.error = None;
        cx.notify();
        Some(backend)
    }

    fn enabled(&self) -> bool {
        self.projection.as_ref().is_some_and(|p| p.enabled)
    }

    fn installed_theme(&self) -> Option<&CommunityThemeInstallMetadata> {
        self.projection
            .as_ref()
            .and_then(|p| p.installed_theme.as_ref())
    }

    /// `overrideCssLength`: zero while the custom CSS is off.
    fn override_css_length(&self) -> usize {
        self.projection
            .as_ref()
            .filter(|p| p.override_css_enabled)
            .map_or(0, |p| p.override_css.len())
    }

    fn background_enabled(&self) -> bool {
        !self.decoration_url.is_empty() || self.bg.as_ref().is_some_and(|b| b.enabled)
    }

    /// `backgroundImageMode`: `decoration` while a decoration image is set.
    fn background_mode(&self) -> &'static str {
        if !self.decoration_url.is_empty() {
            return "decoration";
        }
        match self.bg.as_ref().map(|b| b.mode) {
            Some(BackgroundImageMode::Daily) => "daily",
            Some(BackgroundImageMode::Custom) => "custom",
            _ => "off",
        }
    }

    fn active_source(&self) -> ThemeSource {
        resolve_active_source(self.background_enabled(), self.enabled(), false)
    }

    /// `visibleSource`.
    fn visible_source(&self) -> ThemeSource {
        match self.active_source() {
            ThemeSource::BuiltIn => self.selected_source,
            active => active,
        }
    }

    fn theme_controls_accent(&self) -> bool {
        controls_accent(self.enabled(), self.installed_theme(), None)
    }

    fn accent_controlled(&self) -> bool {
        self.theme_controls_accent() && !self.accent_override
    }

    fn theme_mode_switchable(&self) -> bool {
        self.active_source() == ThemeSource::Community
            && !controls_theme_mode(self.enabled(), self.installed_theme(), None)
    }

    // ------------------------------------------------------------ Loading

    /// The saved appearance, the host's theme and background state, then
    /// the catalog and download counts (`useThemesController`'s effects).
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.started = true;
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.started = false;
            return;
        };
        self.loading = true;
        cx.spawn_in(window, async move |this, cx| {
            let saved = backend
                .call(|h| {
                    (
                        h.config_string(CONFIG_THEME_MODE, "system"),
                        h.config_string(CONFIG_THEME_COLOR, "default"),
                        h.config_bool(CONFIG_ACCENT_OVERRIDE, false),
                        h.config_string(CONFIG_SCRIM, "balanced"),
                        h.config_string(CONFIG_DECORATION, ""),
                        h.background_image_projection(),
                    )
                })
                .await;
            let projection = backend
                .call_async(|h| async move { h.initialize_community_theme().await.ok() })
                .await
                .flatten();
            let _ = this.update_in(cx, |page, window, cx| {
                if let Some((mode, color, accent, scrim, decoration, bg)) = saved {
                    page.theme_mode = mode;
                    page.theme_color = normalize_theme_color(&color);
                    page.accent_override = accent;
                    page.scrim = if logic::SCRIM_LEVELS.contains(&scrim.as_str()) {
                        scrim
                    } else {
                        "balanced".into()
                    };
                    page.decoration_url = decoration.trim().to_string();
                    page.bg = Some(bg);
                    page.sync_rotation_input(window, cx);
                }
                if let Some(color) = normalize_custom_theme_color(&page.theme_color) {
                    page.hex.update(cx, |i, cx| i.set_value(color, window, cx));
                }
                page.apply_projection(projection, window, cx);
                if page.enabled()
                    || page
                        .projection
                        .as_ref()
                        .is_some_and(|p| p.override_css_enabled)
                {
                    page.css_open = true;
                }
                cx.notify();
            });
            let (catalog, stats) = (backend.clone(), backend);
            let catalog = catalog
                .call_async(|h| async move {
                    h.community_theme_catalog().await.map_err(|e| e.to_string())
                })
                .await;
            let stats = stats
                .call_async(|h| async move { h.community_theme_stats().await.ok() })
                .await
                .flatten();
            let _ = this.update_in(cx, |page, _, cx| {
                page.loading = false;
                match catalog {
                    Some(Ok(catalog)) => page.catalog = catalog.themes,
                    Some(Err(error)) if page.catalog.is_empty() => page.error = Some(error),
                    _ => {}
                }
                page.stats = stats.unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    /// Takes a host projection and puts the custom CSS into the editor.
    fn apply_projection(
        &mut self,
        projection: Option<CommunityThemeProjection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(projection) = projection else {
            return;
        };
        let css = projection.override_css.clone();
        // Unsaved CSS stays in the editor; otherwise it follows the saved one.
        let follows = editor_follows_saved(
            self.css.read(cx).value().as_ref(),
            self.projection
                .as_ref()
                .map_or("", |p| p.override_css.as_str()),
        );
        self.projection = Some(projection);
        if follows && self.css.read(cx).value().as_ref() != css.as_str() {
            self.css.update(cx, |i, cx| i.set_value(css, window, cx));
        }
        if self.override_css_length() > 0 {
            self.css_open = true;
        }
    }

    /// `refreshCatalog`: `loadCatalog`, with the failure as a toast.
    fn refresh_catalog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.begin_request(cx) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call_async(|h| async move {
                    h.community_theme_catalog().await.map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update_in(cx, |page, _, cx| {
                page.loading = false;
                match result {
                    Some(Ok(catalog)) => page.catalog = catalog.themes,
                    other => {
                        let message = other.and_then(Result::err).unwrap_or_default();
                        if page.catalog.is_empty() && !message.is_empty() {
                            page.error = Some(message.clone());
                        }
                        let title = if message.is_empty() {
                            t("view.community_themes.toast.check_failed", cx).to_string()
                        } else {
                            message
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Appearance

    /// `setThemeModePreference`: stored, and the kit's mode follows (the
    /// OS appearance for `system`). A community theme that owns the mode
    /// leaves it as is.
    fn update_theme_mode(&mut self, mode: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_source() == ThemeSource::Community
            && controls_theme_mode(self.enabled(), self.installed_theme(), None)
        {
            return;
        }
        self.theme_mode = mode.to_string();
        apply::set_theme_mode(mode, &self.session, window, cx);
        cx.notify();
    }

    /// `setThemeColorPreference` (not while the theme owns the accent).
    fn update_theme_color(&mut self, color: &str, cx: &mut Context<Self>) {
        if self.accent_controlled() {
            return;
        }
        let color = normalize_theme_color(color);
        self.theme_color = color.clone();
        apply::set_theme_color(&color, cx);
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(CONFIG_THEME_COLOR, color)], cx)
        });
        cx.notify();
    }

    /// `commitCustomColor`.
    fn commit_custom_color(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        match normalize_custom_theme_color(value) {
            Some(color) => {
                self.hex
                    .update(cx, |i, cx| i.set_value(color.clone(), window, cx));
                self.update_theme_color(&color, cx);
            }
            None => {
                let fallback = normalize_custom_theme_color(&self.theme_color)
                    .unwrap_or_else(|| DEFAULT_CUSTOM_THEME_COLOR.to_string());
                self.hex
                    .update(cx, |i, cx| i.set_value(fallback, window, cx));
            }
        }
    }

    /// `setCommunityThemeAccentOverride`.
    fn update_accent_override(&mut self, value: bool, cx: &mut Context<Self>) {
        self.accent_override = value;
        apply::set_accent_override(value, cx);
        self.session.update(cx, |s, cx| {
            s.set_config(vec![(CONFIG_ACCENT_OVERRIDE, value.to_string())], cx)
        });
        cx.notify();
    }

    // ------------------------------------------------------------ Source

    /// `selectBuiltInSource`.
    fn select_built_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_source = ThemeSource::BuiltIn;
        if self.background_enabled() {
            self.disable_background(window, cx);
        }
        if self.enabled() {
            self.run_community(
                CommunityThemeConfigureInput::Disable,
                None,
                "view.themes.toast.source_failed",
                window,
                cx,
            );
        }
        cx.notify();
    }

    /// `selectBackgroundSource`.
    fn select_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_source = ThemeSource::Background;
        let has_custom = self.bg.as_ref().is_some_and(|b| b.custom_source.is_some());
        let next = match self.bg.as_ref().map(|b| b.mode) {
            _ if !self.decoration_url.is_empty() => "decoration",
            Some(BackgroundImageMode::Custom) if has_custom => "custom",
            _ => "daily",
        };
        if next == "decoration" && self.enabled() {
            self.run_community(
                CommunityThemeConfigureInput::Disable,
                None,
                "view.background_image.toast.failed",
                window,
                cx,
            );
        }
        self.set_background_mode(next, window, cx);
        cx.notify();
    }

    /// `selectCommunitySource`.
    fn select_community(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_source = ThemeSource::Community;
        if self.background_enabled() {
            self.disable_background(window, cx);
        }
        if !self.enabled() {
            if let Some(id) = self.installed_theme().map(|t| t.theme_id.clone()) {
                self.run_community(
                    CommunityThemeConfigureInput::Enable { theme_id: Some(id) },
                    None,
                    "view.community_themes.toast.theme_failed",
                    window,
                    cx,
                );
            }
        }
        cx.notify();
    }

    // ------------------------------------------------------------ Community

    /// `runCommunityThemeCommand` and its toasts.
    fn run_community(
        &mut self,
        input: CommunityThemeConfigureInput,
        success: Option<&'static str>,
        failure: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.begin_request(cx) else {
            return;
        };
        // Saving or clearing the override settles the draft it started from.
        let settles = matches!(input, CommunityThemeConfigureInput::SetOverride { .. })
            .then(|| self.css.read(cx).value().to_string());
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    h.configure_community_theme(input)
                        .await
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update_in(cx, |page, window, cx| {
                page.loading = false;
                match result {
                    Some(Ok(projection)) => {
                        let css = projection.override_css.clone();
                        page.apply_projection(Some(projection), window, cx);
                        if settles.is_some_and(|sent| page.css.read(cx).value().as_ref() == sent) {
                            page.css.update(cx, |i, cx| i.set_value(css, window, cx));
                        }
                        if let Some(key) = success {
                            toast(ToastKind::Success, t(key, cx), cx);
                        }
                        if page.enabled() && page.background_enabled() {
                            page.refresh_background_state(window, cx);
                        }
                    }
                    other => {
                        let message = other.and_then(Result::err).unwrap_or_default();
                        let title = if message.is_empty() {
                            t(failure, cx).to_string()
                        } else {
                            page.error = Some(message.clone());
                            message
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `installTheme` (a user action from the Install button): installs
    /// and enables the theme, then reports the install (`reportCommunityThemeInstall`)
    /// and counts it in the shown downloads.
    fn install_theme(&mut self, theme_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.begin_request(cx) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let id = theme_id.clone();
            let result = backend
                .call_async(move |h| async move {
                    h.configure_community_theme(CommunityThemeConfigureInput::Install {
                        theme_id: id,
                    })
                    .await
                    .map_err(|e| e.to_string())
                })
                .await;
            let installed = matches!(&result, Some(Ok(p)) if p.installed_theme.is_some());
            let reported = if installed {
                let id = theme_id.clone();
                backend
                    .call_async(move |h| async move { h.report_community_theme_install(&id).await })
                    .await
                    .unwrap_or(false)
            } else {
                false
            };
            let _ = this.update_in(cx, |page, window, cx| {
                page.loading = false;
                match result {
                    Some(Ok(projection)) if installed => {
                        page.apply_projection(Some(projection), window, cx);
                        if reported {
                            page.stats
                                .entry(theme_id.clone())
                                .or_insert(CommunityThemeStatsEntry { downloads: 0 })
                                .downloads += 1;
                        }
                        toast(
                            ToastKind::Success,
                            t("view.community_themes.toast.theme_enabled", cx),
                            cx,
                        );
                        if page.enabled() && page.background_enabled() {
                            page.refresh_background_state(window, cx);
                        }
                    }
                    other => {
                        // `Community theme was not installed: {id}.`
                        let message = match other {
                            Some(Err(message)) => message,
                            Some(Ok(_)) => {
                                format!("Community theme was not installed: {theme_id}.")
                            }
                            None => String::new(),
                        };
                        let title = if message.is_empty() {
                            t("view.community_themes.toast.theme_failed", cx).to_string()
                        } else {
                            page.error = Some(message.clone());
                            message
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `updateTheme` / `updateCommunityTheme`: updates one installed theme.
    fn update_theme(&mut self, theme_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.begin_request(cx) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = update::update_installed(&backend, theme_id).await;
            let _ = this.update_in(cx, |page, window, cx| {
                page.loading = false;
                match result {
                    Ok(projection) => {
                        let version = projection.version.clone();
                        page.apply_projection(Some(projection.projection), window, cx);
                        toast(
                            ToastKind::Success,
                            t_with(
                                "view.community_themes.toast.theme_updated",
                                &[("version", version)],
                                cx,
                            ),
                            cx,
                        );
                    }
                    Err(message) => {
                        page.error = Some(message.clone());
                        toast(ToastKind::Error, update::failure_title(message, cx), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `updateAllThemes`: every theme with an update, one after the other,
    /// stopping at the first failure.
    fn update_all_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.projection.as_ref().map_or_else(Vec::new, |p| {
            p.updates.iter().map(|u| u.theme_id.clone()).collect()
        });
        let Some(backend) = self.begin_request(cx) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let mut last = None;
                    for theme_id in ids {
                        last = Some(
                            h.configure_community_theme(CommunityThemeConfigureInput::Update {
                                theme_id,
                            })
                            .await
                            .map_err(|e| e.to_string())?,
                        );
                    }
                    Ok::<_, String>(last)
                })
                .await;
            let _ = this.update_in(cx, |page, window, cx| {
                page.loading = false;
                match result {
                    Some(Ok(last)) => {
                        page.apply_projection(last, window, cx);
                        toast(
                            ToastKind::Success,
                            t("view.community_themes.toast.all_updated", cx),
                            cx,
                        );
                    }
                    other => {
                        let message = other.and_then(Result::err).unwrap_or_default();
                        page.error = Some(message.clone());
                        toast(ToastKind::Error, update::failure_title(message, cx), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `runPrimaryAction` (the detail dialog's button): update, enable the
    /// installed theme, or install it.
    fn run_primary_action(
        &mut self,
        entry: &logic::ThemeEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if entry.latest_version.is_some() {
            self.update_theme(entry.id.clone(), window, cx);
        } else if entry.installed {
            self.enable_theme(entry.id.clone(), window, cx);
        } else if entry.manifest.is_some() {
            self.install_theme(entry.id.clone(), window, cx);
        }
    }

    /// Re-reads the host's community theme state when the session has seen
    /// a newer `communityThemeState` event than the page shows.
    fn follow_session_projection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.started {
            return;
        }
        let (community, background) = {
            let ancillary = &self.session.read(cx).ancillary;
            (
                ancillary["communityThemeState"]["revision"].as_u64(),
                ancillary["backgroundImageState"]["revision"].as_u64(),
            )
        };
        // The wallpaper rotates on its own.
        if let (Some(revision), Some(shown)) = (background, self.bg.as_ref().map(|b| b.revision)) {
            if revision > shown && revision != self.background_asked {
                self.background_asked = revision;
                self.refresh_background_state(window, cx);
            }
        }
        if self.loading {
            return;
        }
        let shown = self.projection.as_ref().map(|p| p.revision);
        let (Some(revision), Some(shown)) = (community, shown) else {
            return;
        };
        if revision <= shown || revision == self.community_asked {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.community_asked = revision;
        cx.spawn_in(window, async move |this, cx| {
            let projection = backend
                .call_async(|h| async move { h.initialize_community_theme().await.ok() })
                .await
                .flatten();
            let _ = this.update_in(cx, |page, window, cx| {
                page.apply_projection(projection, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The catalog and download counts again; what is shown stays when
    /// that fails.
    fn reload_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let catalog = backend
                .call_async(|h| async move { h.community_theme_catalog().await.ok() })
                .await
                .flatten();
            let stats = backend
                .call_async(|h| async move { h.community_theme_stats().await.ok() })
                .await
                .flatten();
            let _ = this.update(cx, |page, cx| {
                if let Some(catalog) = catalog {
                    page.catalog = catalog.themes;
                    page.error = None;
                }
                if let Some(stats) = stats {
                    page.stats = stats;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `disableTheme`.
    fn disable_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_community(
            CommunityThemeConfigureInput::Disable,
            Some("view.community_themes.toast.theme_disabled"),
            "view.community_themes.toast.disable_failed",
            window,
            cx,
        );
    }

    /// `enableTheme`.
    fn enable_theme(&mut self, theme_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.run_community(
            CommunityThemeConfigureInput::Enable {
                theme_id: Some(theme_id),
            },
            Some("view.community_themes.toast.theme_enabled"),
            "view.community_themes.toast.theme_failed",
            window,
            cx,
        );
    }

    /// `deleteTheme`: after a confirmation.
    fn delete_theme(&mut self, theme_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        confirm(
            Confirm {
                details: String::new(),
                title: t("view.community_themes.confirm.delete_theme_title", cx).to_string(),
                description: t("view.community_themes.confirm.delete_theme_description", cx)
                    .to_string(),
                confirm_text: t("common.actions.delete", cx).to_string(),
                cancel_text: t("common.actions.cancel", cx).to_string(),
                destructive: true,
            },
            move |ok, window, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |page, cx| {
                    page.run_community(
                        CommunityThemeConfigureInput::Delete {
                            theme_id: Some(theme_id),
                        },
                        Some("view.community_themes.toast.theme_deleted"),
                        "view.community_themes.toast.disable_failed",
                        window,
                        cx,
                    )
                });
            },
            window,
            cx,
        );
    }

    /// `saveOverride`.
    fn save_override(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let css_text = self.css.read(cx).value().to_string();
        self.run_community(
            CommunityThemeConfigureInput::SetOverride { css_text },
            Some("view.community_themes.toast.override_saved"),
            "view.community_themes.toast.theme_failed",
            window,
            cx,
        );
    }

    /// `disableOverride`.
    fn disable_override(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_community(
            CommunityThemeConfigureInput::DisableOverride,
            Some("view.community_themes.toast.override_disabled"),
            "view.community_themes.toast.disable_failed",
            window,
            cx,
        );
    }

    /// `clearOverride`: after a confirmation; the editor empties with it.
    fn clear_override(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        confirm(
            Confirm {
                details: String::new(),
                title: t("view.community_themes.confirm.clear_override_title", cx).to_string(),
                description: t(
                    "view.community_themes.confirm.clear_override_description",
                    cx,
                )
                .to_string(),
                confirm_text: t("common.actions.clear", cx).to_string(),
                cancel_text: t("common.actions.cancel", cx).to_string(),
                destructive: true,
            },
            move |ok, window, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |page, cx| {
                    page.run_community(
                        CommunityThemeConfigureInput::SetOverride {
                            css_text: String::new(),
                        },
                        Some("view.community_themes.toast.override_cleared"),
                        "view.community_themes.toast.disable_failed",
                        window,
                        cx,
                    )
                });
            },
            window,
            cx,
        );
    }

    // ------------------------------------------------------------ Background

    /// Reads the host's background state again (a community theme enabled
    /// over it turns it off).
    fn refresh_background_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let bg = backend.call(|h| h.background_image_projection()).await;
            let _ = this.update_in(cx, |page, window, cx| {
                let before = page.rotation_minutes();
                // An older reply never replaces a newer one.
                if let Some(bg) = bg.filter(|b| {
                    page.bg
                        .as_ref()
                        .is_none_or(|old| old.revision <= b.revision)
                }) {
                    page.bg = Some(bg);
                }
                // Unless it changed, what is being typed stays.
                if page.rotation_minutes() != before {
                    page.sync_rotation_input(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `BackgroundImageSection` shows the rotation as a preset or custom.
    fn sync_rotation_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let minutes = self.rotation_minutes();
        self.rotation_custom = logic::rotation_preset_index(minutes).is_none();
        self.rotation
            .update(cx, |i, cx| i.set_value(minutes.to_string(), window, cx));
    }

    fn rotation_minutes(&self) -> u16 {
        self.bg
            .as_ref()
            .and_then(|b| b.custom_source.as_ref())
            .map_or(logic::DEFAULT_ROTATION_INTERVAL_MINUTES, |s| {
                s.rotation_interval_minutes
            })
    }
}

impl Render for ThemesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.started {
            self.start(window, cx);
        }
        if self.visit.reopened() && !self.loading {
            self.reload_catalog(cx);
        }
        if locale_changed(&mut self.locale, cx) {
            let search = t("view.community_themes.search_placeholder", cx);
            self.search
                .update(cx, |i, cx| i.set_placeholder(search, window, cx));
            let css = t("view.community_themes.override.placeholder", cx);
            self.css
                .update(cx, |i, cx| i.set_placeholder(css, window, cx));
        }
        // The title bar's toggle changes the mode too.
        if let Some(mode) = apply::saved_mode(cx).filter(|mode| *mode != self.theme_mode) {
            self.theme_mode = mode.to_string();
        }
        let source = self.visible_source();
        let mut sections: Vec<AnyElement> = vec![self.source_selector(window, cx)];
        match source {
            ThemeSource::Background => sections.push(self.background_section(cx)),
            ThemeSource::Community => sections.push(self.community_section(window, cx)),
            ThemeSource::BuiltIn => {}
        }
        sections.push(self.accent_picker(window, cx));
        sections.push(self.custom_css_section(window, cx));

        page_scaffold(false)
            .track_focus(&self.focus)
            .child(page_header().child(page_title(t("view.themes.header", cx), cx)))
            .child(
                page_body().child(
                    ScrollArea::new("themes-scroll")
                        .flex_1()
                        .min_h_0()
                        .pr(px(4.))
                        .child(
                            div()
                                .mx_auto()
                                .flex()
                                .flex_col()
                                .w_full()
                                .max_w(px(1152.))
                                .gap(px(12.))
                                .children(sections),
                        ),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrcx_0_application::profile::BackgroundImageConfigureInput;

    #[test]
    fn configure_inputs_deserialize_like_the_webview_sends_them() {
        let input: BackgroundImageConfigureInput =
            serde_json::from_str(r#"{"kind":"enableDaily","providerId":null}"#).unwrap();
        assert!(matches!(
            input,
            BackgroundImageConfigureInput::EnableDaily { provider_id: None }
        ));
        let input: CommunityThemeConfigureInput =
            serde_json::from_str(r#"{"kind":"setOverride","cssText":"a{}"}"#).unwrap();
        assert!(matches!(
            input,
            CommunityThemeConfigureInput::SetOverride { css_text } if css_text == "a{}"
        ));
    }
}
