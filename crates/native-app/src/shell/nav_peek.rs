//! `useNavHoverPeek`: with `navPeekOnHover` on and the nav collapsed,
//! resting the pointer on the icon rail lays the full navigation over the
//! content; leaving it (and its resize edge) closes it again.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gpui::{Hitbox, HitboxBehavior};

use super::*;

/// `NAV_PEEK_OPEN_DELAY_MS`.
const OPEN_DELAY: Duration = Duration::from_millis(250);
/// `NAV_PEEK_CLOSE_DELAY_MS`.
const CLOSE_DELAY: Duration = Duration::from_millis(150);

/// The hook's state (`peeking`, the two timers, the resize flag lives on
/// the shell as `nav_resizing`).
#[derive(Default)]
pub(super) struct NavPeek {
    peeking: bool,
    /// Bumped to cancel a pending open / close timer.
    open_gen: u64,
    close_gen: u64,
    close_pending: bool,
    /// The pointer is over the nav's container (`onPointerEnter` /
    /// `onPointerLeave`).
    pointer_inside: bool,
    /// The route last seen: a change closes the peek.
    route: SharedString,
    /// The resize edge's hitbox (`[data-vrcx-0-resize="nav"]`), this frame.
    pub(super) resizer_hitbox: Rc<RefCell<Option<Hitbox>>>,
    /// A nav menu (context menu or `…` dropdown) is open this frame
    /// (`document.querySelector('[role="menu"]')`).
    pub(super) menu_open: Rc<Cell<bool>>,
}

impl Shell {
    /// `navPeekOnHover && !sidebarOpen && !sidebarWindowMode`.
    pub(super) fn nav_peek_available(&self, cx: &App) -> bool {
        let s = self.session.read(cx);
        s.pref_bool("navPeekOnHover", true)
            && s.nav_collapsed
            && !crate::platform::sidebar_mode::sidebar_mode(cx)
    }

    /// `navPeek.peeking` (`available && peeking`).
    pub(super) fn nav_peeking(&self, cx: &App) -> bool {
        self.nav_peek.peeking && self.nav_peek_available(cx)
    }

    /// The hook's effects, once per render: off when the peek is no longer
    /// available, and on every route change.
    pub(super) fn sync_nav_peek(&mut self, cx: &mut Context<Self>) {
        if !self.nav_peek_available(cx) {
            self.clear_peek_timers();
            self.nav_peek.peeking = false;
        }
        if self.nav_peek.route != self.route {
            self.nav_peek.route = self.route.clone();
            self.clear_peek_timers();
            self.nav_peek.peeking = false;
        }
        // Rebuilt by this frame's open menus.
        self.nav_peek.menu_open.set(false);
    }

    fn clear_peek_timers(&mut self) {
        self.clear_peek_open_timer();
        self.clear_peek_close_timer();
    }

    fn clear_peek_open_timer(&mut self) {
        self.nav_peek.open_gen += 1;
    }

    fn clear_peek_close_timer(&mut self) {
        self.nav_peek.close_gen += 1;
        self.nav_peek.close_pending = false;
    }

    /// `handlePointerEnter`: no peek while a button is held.
    fn nav_peek_enter(&mut self, pressed: bool, cx: &mut Context<Self>) {
        if !self.nav_peek_available(cx) || self.nav_peek.peeking || pressed {
            return;
        }
        self.clear_peek_open_timer();
        let open = self.nav_peek.open_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(OPEN_DELAY).await;
            let _ = this.update(cx, |shell, cx| {
                if shell.nav_peek.open_gen == open {
                    shell.nav_peek.peeking = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `updateCloseTimer`: kept open while resizing, while the pointer is on
    /// the nav or its resize edge, or while a menu is open.
    fn update_peek_close_timer(&mut self, pointer_inside: bool, cx: &mut Context<Self>) {
        let keep_open = self.nav_resizing || pointer_inside || self.nav_peek.menu_open.get();
        if keep_open {
            self.clear_peek_close_timer();
            return;
        }
        if self.nav_peek.close_pending {
            return;
        }
        self.nav_peek.close_pending = true;
        let close = self.nav_peek.close_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CLOSE_DELAY).await;
            let _ = this.update(cx, |shell, cx| {
                if shell.nav_peek.close_gen == close {
                    shell.nav_peek.close_pending = false;
                    shell.nav_peek.peeking = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A pointer move anywhere in the window.
    fn nav_peek_pointer_move(
        &mut self,
        in_container: bool,
        in_resizer: bool,
        pressed: bool,
        cx: &mut Context<Self>,
    ) {
        if in_container != self.nav_peek.pointer_inside {
            self.nav_peek.pointer_inside = in_container;
            if in_container {
                self.nav_peek_enter(pressed, cx);
            } else {
                self.clear_peek_open_timer();
            }
        }
        if self.nav_peeking(cx) {
            self.update_peek_close_timer(in_container || in_resizer, cx);
        }
    }

    /// The pointer left the window (`pointerout` with no `relatedTarget`).
    fn nav_peek_pointer_exit(&mut self, cx: &mut Context<Self>) {
        if self.nav_peek.pointer_inside {
            self.nav_peek.pointer_inside = false;
            self.clear_peek_open_timer();
        }
        if self.nav_peeking(cx) {
            self.update_peek_close_timer(false, cx);
        }
    }

    /// The nav container's hit area (`containerRef` and its pointer
    /// props), with the window-wide pointer listeners the hook adds. Laid
    /// over the whole container, under its rows.
    pub(super) fn nav_peek_hit_area(&self, cx: &mut Context<Self>) -> AnyElement {
        let shell = cx.entity().downgrade();
        let resizer = self.nav_peek.resizer_hitbox.clone();
        gpui::canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                let (moved, moved_shell) = (hitbox.clone(), shell.clone());
                window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Capture {
                        return;
                    }
                    let in_container = moved.is_hovered_at(ev.position, window);
                    let in_resizer = resizer
                        .borrow()
                        .as_ref()
                        .is_some_and(|h| h.is_hovered_at(ev.position, window));
                    let pressed = ev.pressed_button.is_some();
                    let _ = moved_shell.update(cx, |shell, cx| {
                        shell.nav_peek_pointer_move(in_container, in_resizer, pressed, cx)
                    });
                });
                // `onPointerDown: clearOpenTimer`.
                let (down, down_shell) = (hitbox, shell.clone());
                window.on_mouse_event(move |ev: &gpui::MouseDownEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Capture
                        && down.is_hovered_at(ev.position, window)
                    {
                        let _ = down_shell.update(cx, |shell, _| shell.clear_peek_open_timer());
                    }
                });
                window.on_mouse_event(move |_: &gpui::MouseExitEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Capture {
                        let _ = shell.update(cx, |shell, cx| shell.nav_peek_pointer_exit(cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    /// The resize edge's hit area, read by the pointer listener.
    pub(super) fn nav_resizer_hit_area(&self) -> AnyElement {
        let cell = self.nav_peek.resizer_hitbox.clone();
        gpui::canvas(
            move |bounds, window, _| {
                *cell.borrow_mut() = Some(window.insert_hitbox(bounds, HitboxBehavior::Normal));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    /// `setNavPeekOnHoverPreference`: stored and patched into the snapshot.
    pub(super) fn set_nav_peek_on_hover(&mut self, value: bool, cx: &mut Context<Self>) {
        crate::settings::state::Prefs::new(self.session.clone()).set_bool(
            "navPeekOnHover",
            value,
            cx,
        );
        cx.notify();
    }
}
