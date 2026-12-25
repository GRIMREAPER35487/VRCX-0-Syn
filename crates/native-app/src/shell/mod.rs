//! The app frame: `AppTitleBar` over `AppShellLayout` (the nav sidebar, the
//! workspace card with the routed page and the friends side panel) over
//! `AppStatusBar`.

mod nav;
mod nav_peek;
pub mod part;
mod status_bar;
mod title_bar;

use std::collections::HashMap;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, Hsla, SharedString, Window,
    WindowControlArea,
};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::overlay::{
    menubar, DropdownMenu, MenuItem as Item, MenubarTrigger, Side, Tooltip,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::sidebar::{
    sidebar_folder, sidebar_menu_sub, Sidebar, SidebarMenuButton, SidebarMenuSubButton,
};
use vrcx_0_native_kit::theme::{metric, radius_md, text, theme, Palette};

use crate::nav::{Entry, MenuItem};
use crate::session::Session;

/// `vrcx-0-main-content-gutter*` and `--vrcx-0-main-content-radius`.
const GUTTER: f32 = 12.;
const GUTTER_TOP: f32 = 6.;
const GUTTER_BOTTOM: f32 = 10.;
const GUTTER_COLLAPSED: f32 = 4.;
const CONTENT_RADIUS: f32 = 10.;
/// `ShellSidePanel`'s resizer.
const SIDE_PANEL_RESIZER: f32 = 8.;
/// The side panel's default width (before the config loads, and on a
/// double click of its resizer).
const DEFAULT_SIDE_WIDTH: f32 = 320.;
/// `links` (`shared/constants/link.ts`).
const LINK_GITHUB: &str = "https://github.com/GRIMREAPER35487/VRCX-0-Syn";
const LINK_ISSUES: &str = "https://github.com/GRIMREAPER35487/VRCX-0-Syn/issues";
const LINK_DISCORD: &str = "https://discord.gg/fehKP3SVPN";

/// `zoomPreferenceService` and `applyAppFontPreferences`, from the root
/// view's render (login page and shell alike). Both are cached, so they only
/// act when a preference changed.
pub(crate) fn apply_display_prefs(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let s = session.read(cx);
    let zoom = s.zoom_level.clone();
    let family = s.pref_str("appFontFamily").to_string();
    let custom = s.pref_str("customFontFamily").to_string();
    let pack = s.pref_str("appCjkFontPack").to_string();
    crate::platform::zoom::apply_level(&zoom, cx);
    let locale = vrcx_0_native_kit::i18n::current_locale(cx);
    vrcx_0_native_kit::fonts::apply(
        &vrcx_0_native_kit::fonts::FontPrefs {
            family: &family,
            custom_family: &custom,
            cjk_pack: &pack,
            locale,
        },
        cx,
    );
    crate::platform::zoom::sync_window(window);
}

pub struct Shell {
    session: Entity<Session>,
    /// The routed page (`useLocation().pathname` as a nav key).
    route: SharedString,
    /// The route last drawn.
    last_route: SharedString,
    /// The route last drawn in sidebar window mode.
    sidebar_last_route: SharedString,
    /// `useAppZoomShortcuts`' ctrl+wheel gesture.
    wheel_zoom: crate::platform::zoom::WheelZoom,
    wheel_clock: std::time::Instant,
    /// `useNavigationCacheStore().folders`: folders opened or closed by hand.
    folders: HashMap<String, bool>,
    main: AnyElementFactory,
    side: AnyElementFactory,
    parts: part::Parts,
    toaster: Entity<vrcx_0_native_kit::panels::Toaster>,
    /// The side panel resizer is being dragged.
    resizing: bool,
    /// The nav's resize edge is being dragged.
    nav_resizing: bool,
    /// `useNavHoverPeek`: the collapsed nav laid open on hover.
    nav_peek: nav_peek::NavPeek,
    /// The startup hosts (changelog toast, data-dir cleanup) have run for
    /// this sign-in.
    startup_ran: bool,
    /// The status bar's zoom popover is open.
    zoom_open: bool,
    /// The last zoom shortcut toast (`ZOOM_TOAST_ID`).
    zoom_toast: Option<u64>,
    /// Status bar toggles with a request running (`updating`), one bit each.
    toggles_busy: u8,
    /// `useGameIsolationCardStore().open`.
    isolation_open: bool,
    /// `useGameIsolationAccountPrompt`: the account pair already prompted
    /// for, and its toast.
    isolation_prompted: Option<String>,
    isolation_toast: Option<u64>,
    /// The pointer is on a status bar segment whose tooltip shows a live
    /// timer (`useStatusNowMs`): the 1s tick redraws only then, or while the
    /// realtime retry countdown shows.
    status_hover: bool,
    /// The title bar bell: the unseen count (`vrcNotificationStore`'s
    /// `unseenCount`) and `selectCanMarkAllSeen`.
    unseen: usize,
    can_mark_all: bool,
    /// "Mark all read" is running (`markAllSeenProgress !== null`).
    marking_all: bool,
    /// `windowAlwaysOnTop`.
    always_on_top: bool,
    /// The workspace's last measured width in CSS px (0 before the first
    /// frame): the side panel's `100%` in `getResponsiveSidePanelWidth`.
    workspace_width: std::rc::Rc<std::cell::Cell<f32>>,
    /// A tool entry picked while the window was out of reach
    /// (`select_entry`): opened on the next render.
    pending_tool: Option<String>,
    /// `shortcutHintsVisible`: the primary modifier has been held a moment.
    hints_visible: bool,
    /// The primary modifier is down, and a key (or another modifier) came
    /// with it, so the hints stay off until it is let go
    /// (`shortcutHintsSuppressed`).
    hint_held: bool,
    hint_suppressed: bool,
    /// Which hold the 160ms timer belongs to.
    hint_gen: u64,
    /// The modifiers of the last change, to tell what changed.
    hint_mods: gpui::Modifiers,
    /// Hides the hints when the window loses focus (`window` `blur`).
    activation: Option<gpui::Subscription>,
    /// `useRightSidePanelVisibility`'s `routeOpenState`, by path.
    route_open: HashMap<String, bool>,
    route_open_requested: bool,
}

/// Builds the routed page / side panel each frame.
pub type AnyElementFactory = Box<dyn Fn(&SharedString, &mut Window, &mut App) -> AnyElement>;

impl Shell {
    pub fn new(
        session: Entity<Session>,
        main: AnyElementFactory,
        side: AnyElementFactory,
        cx: &mut Context<Self>,
    ) -> Self {
        sync_table_density(&session, cx);
        // Once per app: a main window built again after background mode
        // reuses the session the theme runtime already observes.
        static THEME_INIT: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !THEME_INIT.swap(true, std::sync::atomic::Ordering::AcqRel) {
            crate::themes::apply::init(&session, cx);
        }
        cx.observe(&session, |shell, session, cx| {
            sync_table_density(&session, cx);
            // `CommunityThemeUpdateToastHost` follows the theme state.
            crate::themes::update::sync_update_toast(&session, cx);
            shell.sync_isolation_prompt(cx);
            cx.notify()
        })
        .detach();
        // The tray's Game isolation item, when off, opens the status bar's
        // card (`gameIsolationConfirmRequested`).
        // `capture_background_resume_route`: the page a destroyed main
        // window comes back on.
        let route_shell = cx.weak_entity();
        cx.set_global(crate::platform::main_window::RouteReader(std::rc::Rc::new(
            move |cx| {
                route_shell
                    .upgrade()
                    .map(|shell| shell.read(cx).route.clone())
            },
        )));
        let route =
            crate::platform::main_window::take_resume_route(cx).unwrap_or_else(|| "feed".into());
        let isolation_shell = cx.weak_entity();
        crate::platform::hooks::set_game_isolation_confirm(
            move |_, cx| {
                let _ = isolation_shell.update(cx, |shell, cx| {
                    shell.isolation_open = true;
                    cx.notify();
                });
            },
            cx,
        );
        let toaster = cx.new(|_| vrcx_0_native_kit::panels::Toaster::new());
        cx.set_global(crate::entity::AppSession(session.clone()));
        let modals = cx.new(|_| crate::entity::modal::Modals::default());
        cx.observe(&modals, |_, _, cx| cx.notify()).detach();
        cx.set_global(crate::entity::modal::ModalHost(modals));
        let mut actions = crate::entity::actions::EntityActions {
            toaster: Some(toaster.clone()),
            ..Default::default()
        };
        crate::dialogs::register(&mut actions);
        // Route changes from anywhere (dialog buttons): `navigate(key)`.
        let shell = cx.weak_entity();
        actions.navigate = Some(std::rc::Rc::new(move |key: String, _, cx| {
            let _ = shell.update(cx, |shell: &mut Shell, cx| {
                shell.select_entry(&key, cx);
                cx.notify();
            });
        }));
        cx.set_global(actions);
        // `statusBarTicker`: one 1s tick for every live timer; none while
        // the app is idle (nobody is looking at the clock).
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(1))
                .await;
            let alive = this.update(cx, |shell, cx| {
                if vrcx_0_native_kit::idle::is_idle() {
                    return;
                }
                if shell.status_hover || status_bar::countdown_active(&shell.session, cx) {
                    cx.notify();
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
        Self::spawn_notification_poll(cx);
        Self {
            startup_ran: false,
            toaster,
            session,
            status_hover: false,
            unseen: 0,
            can_mark_all: false,
            marking_all: false,
            always_on_top: false,
            workspace_width: Default::default(),
            pending_tool: None,
            hints_visible: false,
            hint_held: false,
            hint_suppressed: false,
            hint_gen: 0,
            hint_mods: gpui::Modifiers::default(),
            activation: None,
            route_open: HashMap::new(),
            route_open_requested: false,
            route,
            last_route: SharedString::default(),
            sidebar_last_route: SharedString::default(),
            wheel_zoom: Default::default(),
            wheel_clock: std::time::Instant::now(),
            folders: HashMap::new(),
            main,
            side,
            parts: part::Parts::new(cx),
            resizing: false,
            nav_resizing: false,
            nav_peek: Default::default(),
            zoom_open: false,
            zoom_toast: None,
            toggles_busy: 0,
            isolation_open: false,
            isolation_prompted: None,
            isolation_toast: None,
        }
    }
}

/// `tableDensity`: every kit table reads the `TableDensity` global.
fn sync_table_density(session: &Entity<Session>, cx: &mut App) {
    let compact = session.read(cx).pref_str("tableDensity") == "compact";
    let current = cx
        .try_global::<vrcx_0_native_kit::data_table::TableDensity>()
        .map(|d| d.compact);
    if current != Some(compact) {
        cx.set_global(vrcx_0_native_kit::data_table::TableDensity { compact });
    }
}

fn label(entry: &Entry, cx: &App) -> SharedString {
    if entry.custom_label {
        entry.label.clone().into()
    } else {
        t(&entry.label, cx)
    }
}

/// Where the per-route open state of the side panel is kept (the WebView
/// keeps it in localStorage under `VRCX_0_RightSidebarRouteOpenState`).
const ROUTE_OPEN_KEY: &str = "VRCX_0_RightSidebarRouteOpenState";
/// `SHORTCUT_HINT_HOLD_DELAY_MS`.
const HINT_HOLD_DELAY: std::time::Duration = std::time::Duration::from_millis(160);

/// `getDefaultHiddenSidePanelPath` (`sidePanelRoutes.ts`) for the native
/// route keys: the pages whose side panel starts closed, by their path.
fn hidden_side_panel_path(route: &str) -> Option<&'static str> {
    match route {
        "friends-locations" => Some("/friends-locations"),
        "friend-list" => Some("/social/friend-list"),
        "charts-mutual" => Some("/charts/mutual"),
        _ => None,
    }
}

/// `readSidePanelRouteOpenState`: the booleans of the stored object.
fn parse_route_open(raw: &str) -> HashMap<String, bool> {
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|value| value.as_object().cloned())
        .map(|map| {
            map.into_iter()
                .filter_map(|(key, value)| value.as_bool().map(|open| (key, open)))
                .collect()
        })
        .unwrap_or_default()
}

/// The primary modifier (`isMacHost ? 'Meta' : 'Control'`).
fn primary_held(m: &gpui::Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        m.platform
    } else {
        m.control
    }
}

/// `isTextEntryTarget`: a text field has focus.
fn in_text_entry(window: &Window) -> bool {
    window
        .context_stack()
        .iter()
        .any(|c| c.contains(vrcx_0_native_kit::input::TEXT_ENTRY_CONTEXT))
}

/// What a global shortcut asks of the window once the shell is released.
enum KeyEffect {
    /// Handled; nothing more to do.
    Taken,
    QuickSearch(crate::dialogs::quick_search::Navigate),
    DirectAccess(crate::dialogs::quick_search::Navigate),
    Shortcuts,
    ThemeSafeMode,
}

impl Shell {
    /// `rightSidebarOpen`, or the route's own state on the pages that start
    /// with the panel closed (`useRightSidePanelVisibility`).
    pub(super) fn side_panel_open(&self, cx: &App) -> bool {
        match hidden_side_panel_path(&self.route) {
            Some(path) => self.route_open.get(path).copied() == Some(true),
            None => self.session.read(cx).right_sidebar_open,
        }
    }

    /// `toggleSidePanelOpen`: the route's state on the default-hidden pages,
    /// the stored preference elsewhere.
    pub(super) fn toggle_right_sidebar(&mut self, cx: &mut Context<Self>) {
        let Some(path) = hidden_side_panel_path(&self.route) else {
            self.session.update(cx, |s, cx| {
                s.right_sidebar_open = !s.right_sidebar_open;
                s.set_config(
                    vec![("rightSidebarOpen", s.right_sidebar_open.to_string())],
                    cx,
                );
                cx.notify();
            });
            return;
        };
        // `writeSidePanelRouteOpenState`: the other routes' values are kept.
        let open = self.route_open.get(path).copied() != Some(true);
        self.route_open.insert(path.to_string(), open);
        if let Ok(json) = serde_json::to_string(&self.route_open) {
            self.session
                .update(cx, |s, cx| s.set_config(vec![(ROUTE_OPEN_KEY, json)], cx));
        }
        cx.notify();
    }

    /// Reads the stored per-route state once the backend is up.
    fn ensure_route_open_loaded(&mut self, cx: &mut Context<Self>) {
        if self.route_open_requested {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.route_open_requested = true;
        cx.spawn(async move |this, cx| {
            let raw = backend
                .call(|h| h.config_string(ROUTE_OPEN_KEY, ""))
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |shell, cx| {
                // A toggle made before the read came back wins.
                let mut stored = parse_route_open(&raw);
                stored.extend(shell.route_open.drain());
                shell.route_open = stored;
                cx.notify();
            });
        })
        .detach();
    }

    /// `handleKeyDown`'s hint handling: the primary modifier held alone for
    /// 160ms shows the hints; a key or another modifier with it keeps them
    /// off until it is let go.
    fn modifiers_changed(
        &mut self,
        modifiers: &gpui::Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = std::mem::replace(&mut self.hint_mods, *modifiers);
        let held = primary_held(modifiers);
        if held && !primary_held(&previous) {
            self.hint_held = true;
            if self.hint_suppressed || in_text_entry(window) || !self.session.read(cx).ready() {
                return;
            }
            self.hint_gen += 1;
            let hold = self.hint_gen;
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(HINT_HOLD_DELAY).await;
                let _ = this.update_in(cx, |shell, window, cx| {
                    if shell.hint_gen == hold
                        && shell.hint_held
                        && !shell.hint_suppressed
                        && !in_text_entry(window)
                        && shell.session.read(cx).ready()
                    {
                        shell.hints_visible = true;
                        cx.notify();
                    }
                });
            })
            .detach();
        } else if held {
            if previous.shift != modifiers.shift
                || previous.alt != modifiers.alt
                || previous.platform != modifiers.platform
                || previous.function != modifiers.function
            {
                self.suppress_hints(cx);
            }
        } else if primary_held(&previous) {
            self.reset_hints(cx);
        }
    }

    /// A key pressed with the primary modifier held.
    fn suppress_hints(&mut self, cx: &mut Context<Self>) {
        if !self.hint_held {
            return;
        }
        self.hint_suppressed = true;
        self.hide_hints(cx);
    }

    fn hide_hints(&mut self, cx: &mut Context<Self>) {
        self.hint_gen += 1;
        if self.hints_visible {
            self.hints_visible = false;
            cx.notify();
        }
    }

    /// `resetShortcutHints`: the modifier is up, or the window lost focus.
    fn reset_hints(&mut self, cx: &mut Context<Self>) {
        self.hint_held = false;
        self.hint_suppressed = false;
        self.hide_hints(cx);
    }

    /// `useGlobalKeyboardShortcuts` and the shortcut registry's global
    /// entries (`dispatchGlobalShortcut`): what `ev` asks for, or `None` when
    /// it is not a shortcut (or is blocked: text entry, repeat, not ready).
    fn global_key(
        &mut self,
        ev: &gpui::KeyDownEvent,
        in_text: bool,
        cx: &mut Context<Self>,
    ) -> Option<KeyEffect> {
        let m = &ev.keystroke.modifiers;
        // A key with the primary modifier held keeps the hints off.
        if primary_held(m) {
            self.suppress_hints(cx);
        }
        // Zoom (`useAppZoomShortcuts`) and the zoom popover's Escape.
        if self.zoom_key(&ev.keystroke, cx) {
            return Some(KeyEffect::Taken);
        }
        if !(m.control || m.platform) {
            return None;
        }
        let ready = self.session.read(cx).ready();
        match ev.keystroke.key.as_str() {
            // `quick-search` / `direct-access`: Shift and Alt ignored, also
            // typing in a field.
            "k" => Some(KeyEffect::QuickSearch(self.quick_search_navigate(cx))),
            "d" => Some(KeyEffect::DirectAccess(self.quick_search_navigate(cx))),
            // `settings`: Shift and Alt ignored, signed in.
            "," if !in_text && ready => {
                self.select_entry("settings", cx);
                Some(KeyEffect::Taken)
            }
            // `keyboard-shortcuts`.
            "/" if !in_text => Some(KeyEffect::Shortcuts),
            // `theme-safe-mode`: Mod + Alt + Shift + T.
            "t" if m.alt && m.shift && !in_text => Some(KeyEffect::ThemeSafeMode),
            // `friends-sidebar`: Mod + Shift + B, Alt ignored.
            "b" if m.shift => {
                if in_text || !ready {
                    return None;
                }
                self.toggle_right_sidebar(cx);
                Some(KeyEffect::Taken)
            }
            // `collapse-nav`: Mod + B, Alt ignored, also in a field.
            "b" => {
                self.toggle_nav(cx);
                Some(KeyEffect::Taken)
            }
            // `nav-position`: Mod + 1..9 (no Shift or Alt), once, outside
            // fields.
            key if !m.shift && !m.alt && !in_text && !ev.is_held => {
                let position = key.parse::<usize>().ok().filter(|n| (1..=9).contains(n))?;
                self.nav_shortcut(position, cx);
                Some(KeyEffect::Taken)
            }
            _ => None,
        }
    }

    /// `setSidePanelWidth`: clamped, stored when the drag ends.
    fn set_side_width(&mut self, width: f32, save: bool, cx: &mut Context<Self>) {
        let width = crate::session::clamp_side_panel_width(Some(width.round()));
        self.session.update(cx, |s, cx| {
            if s.right_sidebar_width != width {
                s.right_sidebar_width = width;
                cx.notify();
            }
            if save {
                s.set_config(vec![("rightSidebarWidth", width.to_string())], cx);
            }
        });
        cx.notify();
    }

    fn toggle_nav(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| {
            s.nav_collapsed = !s.nav_collapsed;
            s.set_config(vec![("navIsCollapsed", s.nav_collapsed.to_string())], cx);
            cx.notify();
        });
    }
}

/// `--vrcx-0-main-content-preferred-min-width` (45rem) and
/// `--vrcx-0-side-panel-min-width` (15rem).
const MAIN_CONTENT_PREFERRED_MIN: f32 = 720.;
const SIDE_PANEL_MIN: f32 = 240.;

/// Whether the menu dot of `key` should go: its page is open, or it is the
/// Friend Log's and that dot is turned off.
fn menu_mark_stale(key: &str, route: &str, friend_log_dot: bool) -> bool {
    key == route || (key == "friend-log" && !friend_log_dot)
}

/// `max(min-width, min(preferred, 100% - main-min - resizer))`; the
/// preferred width while the workspace is unmeasured.
fn responsive_side_width(preferred: f32, workspace: f32, resizer: f32) -> f32 {
    if workspace <= 0. {
        return preferred;
    }
    let main_min = metric(
        "vrcx-0-main-content-preferred-min-width",
        MAIN_CONTENT_PREFERRED_MIN,
    );
    let side_min = metric("vrcx-0-side-panel-min-width", SIDE_PANEL_MIN);
    preferred.min(workspace - main_min - resizer).max(side_min)
}

/// Records the workspace's width after layout; a change re-renders the
/// shell so the side panel follows it.
fn measure_width(
    cell: std::rc::Rc<std::cell::Cell<f32>>,
    shell: gpui::WeakEntity<Shell>,
) -> impl IntoElement {
    gpui::canvas(
        move |bounds, _, cx| {
            let width = vrcx_0_native_kit::scale::css(bounds.size.width);
            if (width - cell.get()).abs() >= 0.5 {
                cell.set(width);
                let _ = shell.update(cx, |_, cx| cx.notify());
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A resizer's drag, heard window-wide so that a release anywhere ends it,
/// outside the window included (the next move has no button down). `on_move`
/// gets the pointer's x in CSS pixels.
fn drag_listener(
    on_move: impl Fn(f32, &mut Window, &mut App) + 'static,
    on_end: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let end = std::rc::Rc::new(on_end);
            let released = end.clone();
            window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, window, cx| {
                if phase != gpui::DispatchPhase::Capture {
                    return;
                }
                if ev.pressed_button == Some(gpui::MouseButton::Left) {
                    on_move(vrcx_0_native_kit::scale::css(ev.position.x), window, cx);
                } else {
                    end(cx);
                }
            });
            window.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Capture && ev.button == gpui::MouseButton::Left {
                    released(cx);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// A press on something that takes no focus takes it from a text field, as
/// in a browser, so that the field commits what was typed. Drawn first, it
/// hears a press after everything else; a press on a popup or dialog, which
/// block what is under them, is theirs.
fn blur_listener() -> impl IntoElement {
    gpui::canvas(
        |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
        |_, hitbox, window, _| {
            window.on_mouse_event(move |ev: &gpui::MouseDownEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Bubble
                    && ev.button == gpui::MouseButton::Left
                    && !window.default_prevented()
                    && hitbox.is_hovered(window)
                    && in_text_entry(window)
                {
                    window.blur(cx);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The startup hosts, once the runtime snapshot is in.
        let ready = self.session.read(cx).ready();
        if ready && !self.startup_ran {
            self.startup_ran = true;
            let session = self.session.clone();
            // Not leasing the shell while the startup hosts run.
            window.defer(cx, move |window, cx| {
                crate::dialogs::system::on_startup(&session, window, cx);
            });
        } else if !ready {
            self.startup_ran = false;
        }
        let p = theme(cx).palette().clone();
        let (collapsed, side_width) = {
            let s = self.session.read(cx);
            // Before the config loads: the default width.
            let width = if s.right_sidebar_width >= 240. {
                s.right_sidebar_width
            } else {
                DEFAULT_SIDE_WIDTH
            };
            (s.nav_collapsed, width)
        };
        self.ensure_route_open_loaded(cx);
        let right_open = self.side_panel_open(cx);
        // The hold-Mod hints reset when the window loses focus.
        if self.activation.is_none() {
            self.activation = Some(cx.observe_window_activation(window, |shell, window, cx| {
                if !window.is_window_active() {
                    shell.reset_hints(cx);
                }
            }));
        }
        if let Some(key) = self.pending_tool.take() {
            let session = self.session.clone();
            window.defer(cx, move |window, cx| {
                crate::dialogs::tools::open_tool(&session, &key, window, cx)
            });
        }
        let resizing = self.resizing;
        let shell_for_resize = cx.entity().downgrade();
        if self.last_route != self.route {
            self.last_route = self.route.clone();
            crate::revisions::route_changed();
        }
        // `notifyShellMenu` leaves the page that is open without a dot, and
        // turning the Friend Log dot off takes the lit one away.
        let s = self.session.read(cx);
        let friend_log_dot = s.pref_bool("friendLogNotificationDot", true);
        let stale = |key: &String| menu_mark_stale(key, &self.route, friend_log_dot);
        if s.notified_menus.iter().any(stale) {
            let (session, route) = (self.session.clone(), self.route.clone());
            window.defer(cx, move |_, cx| {
                session.update(cx, |s, cx| {
                    s.notified_menus
                        .retain(|key| !menu_mark_stale(key, &route, friend_log_dot));
                    cx.notify();
                });
            });
        }
        // Sidebar window mode: only the side panel, full width, no nav
        // (`AppShellLayout`'s `sidebarWindowMode`). Leaving the route the
        // mode was entered on restores the normal window
        // (`SidebarWindowModeRouteEffect`).
        let sidebar = crate::platform::sidebar_mode::sidebar_mode(cx);
        if sidebar && !self.sidebar_last_route.is_empty() && self.sidebar_last_route != self.route {
            cx.defer(crate::platform::sidebar_mode::restore_for_intent);
        }
        self.sidebar_last_route = self.route.clone();
        self.sync_nav_peek(cx);
        self.sync_parts(sidebar, cx);
        let main = self.parts.draw(part::Kind::Main, cx);
        let side = (right_open || sidebar).then(|| self.parts.draw(part::Kind::Side, cx));
        // `--vrcx-0-main-content-gutter` / `-radius` / `--vrcx-0-side-panel-
        // resizer-width`: a theme's size hooks, else the defaults.
        let gutter = metric("vrcx-0-main-content-gutter", GUTTER);
        let content_radius = metric("vrcx-0-main-content-radius", CONTENT_RADIUS);
        let resizer = metric("vrcx-0-side-panel-resizer-width", SIDE_PANEL_RESIZER);
        // `getResponsiveSidePanelWidth`: the panel gives way first, keeping
        // the main content at its preferred minimum width.
        let side_width = responsive_side_width(side_width, self.workspace_width.get(), resizer);
        let side_frost = sidebar
            .then(|| {
                crate::themes::frost_layer(
                    crate::themes::surface::SIDE_PANEL,
                    gpui::px(0.),
                    window,
                    cx,
                )
            })
            .flatten();
        let workspace = div()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .mt(px(metric("vrcx-0-main-content-gutter-top", GUTTER_TOP)))
            .mb(px(metric(
                "vrcx-0-main-content-gutter-bottom",
                GUTTER_BOTTOM,
            )))
            .mr(px(gutter))
            .ml(px(if collapsed {
                metric("vrcx-0-main-content-gutter-collapsed", GUTTER_COLLAPSED)
            } else {
                gutter
            }))
            .rounded(px(content_radius))
            .bg(p.get("vrcx-0-main-content-surface"))
            .child(measure_width(
                self.workspace_width.clone(),
                cx.entity().downgrade(),
            ))
            .children(crate::themes::frost_layer(
                crate::themes::surface::MAIN_CONTENT,
                px(content_radius),
                window,
                cx,
            ))
            // `inset 0 1px 0 highlight, 0 0 0 1px edge, lift`.
            .shadow(vec![
                gpui::BoxShadow {
                    color: gpui::hsla(0., 0., 0., 0.65),
                    offset: gpui::point(px(0.), px(8.)),
                    blur_radius: px(20.),
                    spread_radius: px(-10.),
                    inset: false,
                },
                gpui::BoxShadow {
                    color: p.get("vrcx-0-main-content-edge"),
                    offset: gpui::point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(1.),
                    inset: false,
                },
                gpui::BoxShadow {
                    color: p.get("vrcx-0-main-content-highlight"),
                    offset: gpui::point(px(0.), px(1.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.),
                    inset: true,
                },
            ])
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .when(sidebar, |el| el.hidden())
                    .child(main),
            )
            .when_some(side, |el, side| {
                if sidebar {
                    // `.vrcx-0-side-panel[data-window-sidebar-mode='true']`.
                    return el.child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .bg(p.get("vrcx-0-side-panel-surface"))
                            .children(side_frost)
                            .child(side),
                    );
                }
                el.child(
                    div()
                        .id("side-panel-resizer")
                        .group("side-panel-resizer")
                        .relative()
                        .flex_none()
                        .w(px(resizer))
                        .h_full()
                        .cursor_col_resize()
                        .on_mouse_down(gpui::MouseButton::Left, {
                            let shell = shell_for_resize.clone();
                            move |_, _, cx| {
                                let _ = shell.update(cx, |shell, cx| {
                                    shell.resizing = true;
                                    cx.notify();
                                });
                                cx.stop_propagation();
                            }
                        })
                        // Double click: back to the default width.
                        .on_click({
                            let shell = shell_for_resize.clone();
                            move |ev, _, cx| {
                                if ev.click_count() == 2 {
                                    let _ = shell.update(cx, |shell, cx| {
                                        shell.set_side_width(DEFAULT_SIDE_WIDTH, true, cx)
                                    });
                                }
                            }
                        })
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(px(resizer / 2.))
                                .w(px(1.))
                                .bg(if resizing {
                                    p.get("ring")
                                } else {
                                    p.get("vrcx-0-workspace-divider")
                                })
                                .group_hover("side-panel-resizer", |s| s.bg(p.get("ring"))),
                        ),
                )
                .child(div().flex_none().w(px(side_width)).h_full().child(side))
            });
        // The nav, and its peek panel laid over the content.
        let (nav, nav_peek) = if sidebar {
            (None, None)
        } else {
            let nav = self.parts.draw(part::Kind::Nav, cx);
            if self.nav_peeking(cx) {
                (Some(nav::rail()), Some(nav))
            } else {
                (Some(nav), None)
            }
        };
        let nav_resizer = self.nav_resizer(cx);
        let shell = cx.entity().downgrade();
        let drag = shell.clone();
        let drop = shell.clone();
        let nav_drag = shell.clone();
        let nav_drop = shell.clone();
        let modifiers_shell = shell.clone();
        div()
            .size_full()
            // `appIdleService`'s activity events.
            .child(vrcx_0_native_kit::idle::activity_listener())
            .child(blur_listener())
            // The side panel resizer's drag: the panel ends at the window's
            // right gutter, so its width follows the pointer.
            .when(self.resizing, |el| {
                el.cursor_col_resize().child(drag_listener(
                    move |x, window, cx| {
                        let right =
                            vrcx_0_native_kit::scale::css(window.viewport_size().width) - gutter;
                        let width = right - x - resizer / 2.;
                        let _ = drag.update(cx, |shell, cx| shell.set_side_width(width, false, cx));
                    },
                    move |cx| {
                        let _ = drop.update(cx, |shell, cx| {
                            if std::mem::take(&mut shell.resizing) {
                                let width = shell.session.read(cx).right_sidebar_width;
                                shell.set_side_width(width, true, cx);
                            }
                        });
                    },
                ))
            })
            // The nav resize edge's drag: the sidebar ends at the pointer.
            .when(self.nav_resizing, |el| {
                el.cursor_col_resize().child(drag_listener(
                    move |x, _, cx| {
                        let _ = nav_drag.update(cx, |shell, cx| shell.set_nav_width(x, false, cx));
                    },
                    move |cx| {
                        let _ = nav_drop.update(cx, |shell, cx| {
                            if std::mem::take(&mut shell.nav_resizing) {
                                let width = shell.session.read(cx).nav_width;
                                shell.set_nav_width(width, true, cx);
                            }
                        });
                    },
                ))
            })
            // The global shortcuts (`useGlobalKeyboardShortcuts`).
            .on_key_down(move |ev: &gpui::KeyDownEvent, window, cx| {
                let in_text = in_text_entry(window);
                let effect = shell
                    .update(cx, |shell, cx| shell.global_key(ev, in_text, cx))
                    .ok()
                    .flatten();
                let Some(effect) = effect else {
                    return;
                };
                match effect {
                    KeyEffect::Taken => {}
                    KeyEffect::QuickSearch(navigate) => {
                        crate::dialogs::quick_search::open(navigate, window, cx)
                    }
                    KeyEffect::DirectAccess(navigate) => {
                        crate::dialogs::quick_search::direct_access_from_clipboard(
                            navigate, window, cx,
                        )
                    }
                    KeyEffect::Shortcuts => crate::dialogs::shortcuts::toggle(window, cx),
                    KeyEffect::ThemeSafeMode => {
                        crate::dialogs::shortcuts::toggle_theme_safe_mode(cx);
                    }
                }
                cx.stop_propagation();
            })
            // Holding the primary modifier shows the shortcut hints.
            .on_modifiers_changed({
                let shell = modifiers_shell;
                move |ev: &gpui::ModifiersChangedEvent, window, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        shell.modifiers_changed(&ev.modifiers, window, cx)
                    });
                }
            })
            .relative()
            .flex()
            .flex_col()
            .font(vrcx_0_native_kit::theme::app_font(cx))
            // Ctrl+wheel zoom, ahead of every scroll container.
            .child({
                let shell = cx.entity().downgrade();
                gpui::canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let shell = shell;
                        window.on_mouse_event(move |ev: &gpui::ScrollEvent, phase, _, cx| {
                            if phase != gpui::DispatchPhase::Capture {
                                return;
                            }
                            let taken = shell
                                .update(cx, |shell, cx| shell.wheel_zoom(ev, cx))
                                .unwrap_or(false);
                            if taken {
                                cx.stop_propagation();
                            }
                        });
                    },
                )
                .absolute()
                .size_0()
            })
            .bg(p.get("vrcx-0-app-surface"))
            .text_color(p.get("foreground"))
            .children(crate::themes::background_layer(window, cx))
            .child(self.parts.draw(part::Kind::Title, cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .children(nav)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .relative()
                            .bg(p.get("vrcx-0-main-surface"))
                            .children(crate::themes::frost_layer(
                                crate::themes::surface::MAIN_SHELL,
                                gpui::px(0.),
                                window,
                                cx,
                            ))
                            .children(crate::themes::main_content_background_layer(window, cx))
                            .child(workspace),
                    )
                    .children(nav_peek)
                    .children(nav_resizer.filter(|_| !sidebar)),
            )
            .child(self.parts.draw(part::Kind::Status, cx))
            .children(crate::notifications::drawer(window, cx))
            .children(crate::privacy_lock::overlay(&self.session, window, cx))
            .children(self.collapsed_hints(window, cx))
            .child(self.parts.draw(part::Kind::Dialogs, cx))
            .child(vrcx_0_native_kit::panels::Toasts::new(&self.toaster))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_dots_of_the_open_page_or_a_turned_off_log_go() {
        assert!(menu_mark_stale("notification", "notification", true));
        assert!(menu_mark_stale("friend-log", "friend-log", true));
        assert!(menu_mark_stale("friend-log", "feed", false));
        assert!(!menu_mark_stale("friend-log", "feed", true));
        assert!(!menu_mark_stale("notification", "feed", false));
    }
}
