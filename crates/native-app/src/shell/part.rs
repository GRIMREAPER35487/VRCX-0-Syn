//! The parts of the frame (title bar, nav, page, side panel, status bar),
//! each a view of its own, so scrolling one doesn't redraw the others.
//!
//! While something scrolls ([`scrolling`]) or a dialog covers the frame, a
//! part keeps what it drew last until the shell is notified, which every
//! session change does. Any other frame draws all of them, as if they were
//! part of the shell. A change nobody announced shows within [`CATCH_UP`].

use std::time::Duration;

use gpui::{
    canvas, div, prelude::*, AnyElement, Bounds, Context, Entity, Pixels, StyleRefinement,
    WeakEntity, Window,
};
use vrcx_0_native_kit::smooth_scroll::{scroll_position, scrolling};

use super::Shell;

/// The timing harness: draw everything on every frame, to compare.
#[cfg(feature = "harness")]
pub static DRAW_ALL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How long after a frame that kept parts every part is drawn again.
const CATCH_UP: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Title,
    Nav,
    Main,
    Side,
    Status,
    /// The dialogs over the frame. Never kept: they are what draws while
    /// they are open.
    Dialogs,
}

pub(super) struct Part {
    shell: WeakEntity<Shell>,
    kind: Kind,
    /// Where it was last drawn.
    bounds: Option<Bounds<Pixels>>,
    /// [`Kind::Dialogs`]: one is open.
    open: bool,
}

impl Part {
    fn new(shell: &Entity<Shell>, kind: Kind, cx: &mut Context<Self>) -> Self {
        cx.observe(shell, |_, _, cx| cx.notify()).detach();
        Self {
            shell: shell.downgrade(),
            kind,
            bounds: None,
            open: false,
        }
    }
}

impl Render for Part {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = self.kind;
        let content = self.shell.update(cx, |shell, cx| match kind {
            Kind::Title => Some(shell.title_bar(window, cx)),
            Kind::Nav => Some(shell.nav(window, cx)),
            Kind::Main => Some((shell.main)(&shell.route, window, cx)),
            Kind::Side => Some((shell.side)(&shell.route, window, cx)),
            Kind::Status => Some(shell.status_bar(window, cx)),
            Kind::Dialogs => None,
        });
        let content: Option<AnyElement> = match (content, kind) {
            (Ok(_), Kind::Dialogs) => {
                let layers: Vec<AnyElement> = [
                    crate::dialogs::host::host(window, cx),
                    crate::dialogs::shortcuts::host(cx),
                    crate::entity::modal::modal_host(window, cx),
                ]
                .into_iter()
                .flatten()
                .collect();
                self.open = !layers.is_empty();
                return div().children(layers).into_any_element();
            }
            (content, _) => content.ok().flatten(),
        };
        // The peeking nav places itself over the content.
        if kind == Kind::Nav
            && self
                .shell
                .read_with(cx, |shell, cx| shell.nav_peeking(cx))
                .unwrap_or(false)
        {
            return content.unwrap_or_else(|| div().into_any_element());
        }
        let part = cx.entity().downgrade();
        div()
            .relative()
            .flex()
            .map(|el| match kind {
                Kind::Main => el
                    .flex_col()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden(),
                Kind::Side => el.flex_col().size_full(),
                Kind::Nav => el.flex_none().h_full(),
                Kind::Title | Kind::Status | Kind::Dialogs => el.flex_col().flex_none().w_full(),
            })
            .children(content)
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let _ = part.update(cx, |part, _| part.bounds = Some(bounds));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }
}

/// The shell's parts, and whether this frame keeps them.
pub(super) struct Parts {
    title: Entity<Part>,
    nav: Entity<Part>,
    main: Entity<Part>,
    side: Entity<Part>,
    status: Entity<Part>,
    dialogs: Entity<Part>,
    keep: bool,
    keep_main: bool,
    /// The [`CATCH_UP`] timer runs.
    catching_up: bool,
    /// It ran out: this frame draws everything.
    due: bool,
}

impl Parts {
    pub(super) fn new(cx: &mut Context<Shell>) -> Self {
        let shell = cx.entity();
        let mut part = |kind| cx.new(|cx| Part::new(&shell, kind, cx));
        Self {
            title: part(Kind::Title),
            nav: part(Kind::Nav),
            main: part(Kind::Main),
            side: part(Kind::Side),
            status: part(Kind::Status),
            dialogs: part(Kind::Dialogs),
            keep: false,
            keep_main: true,
            catching_up: false,
            due: false,
        }
    }

    /// One part, kept from the last frame when this one only draws something
    /// else.
    pub(super) fn draw(&self, kind: Kind, cx: &gpui::App) -> AnyElement {
        let part = match kind {
            Kind::Title => &self.title,
            Kind::Nav => &self.nav,
            Kind::Main => &self.main,
            Kind::Side => &self.side,
            Kind::Status => &self.status,
            Kind::Dialogs => &self.dialogs,
        };
        let drawn = part.read(cx).bounds;
        // The scrolled part is drawn anyway. Kept views inside it (the
        // graph's stage) would be drawn too if it counted as kept.
        let covered = self.dialogs.read(cx).open;
        let scrolled = !covered
            && drawn
                .zip(scroll_position())
                .is_some_and(|(bounds, at)| bounds.contains(&at));
        let keep = self.keep && !scrolled && (kind != Kind::Main || self.keep_main);
        let Some(bounds) = drawn.filter(|_| keep) else {
            return part.clone().into_any_element();
        };
        let style = StyleRefinement::default();
        let style = match kind {
            Kind::Main | Kind::Side => style.size_full(),
            Kind::Nav => style.flex_none().h_full().w(bounds.size.width),
            Kind::Title | Kind::Status => style.flex_none().w_full().h(bounds.size.height),
            Kind::Dialogs => return part.clone().into_any_element(),
        };
        part.clone().cached(style).into_any_element()
    }
}

impl Shell {
    /// Decides whether this frame keeps the parts nothing changed in.
    pub(super) fn sync_parts(&mut self, sidebar: bool, cx: &mut Context<Self>) {
        let covered = self.parts.dialogs.read(cx).open;
        // Drawing a kept view again also draws every view it keeps itself,
        // for the graph all of its links. Not kept, it keeps those.
        self.parts.keep_main = !self.route.starts_with("charts");
        self.parts.keep = (scrolling() || covered)
            && !std::mem::take(&mut self.parts.due)
            && !sidebar
            && !self.resizing
            && !self.nav_resizing
            && !self.nav_peeking(cx);
        #[cfg(feature = "harness")]
        if DRAW_ALL.load(std::sync::atomic::Ordering::Relaxed) {
            self.parts.keep = false;
        }
        if !self.parts.keep || self.parts.catching_up {
            return;
        }
        self.parts.catching_up = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CATCH_UP).await;
            let _ = this.update(cx, |shell, cx| {
                shell.parts.catching_up = false;
                shell.parts.due = true;
                cx.notify();
            });
        })
        .detach();
    }
}
