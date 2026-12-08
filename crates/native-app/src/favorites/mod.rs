//! The `favorite-friends`, `favorite-worlds` and `favorite-avatars` pages
//! (`FavoritesPage.tsx`).
//!
//! Stub: being ported.

use gpui::{div, prelude::*, px, Context, Entity, Window};

use crate::session::Session;

/// Which favorites the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Friend,
    World,
    Avatar,
}

pub struct FavoritesPage {
    session: Entity<Session>,
    kind: Kind,
}

impl FavoritesPage {
    pub fn new(
        session: Entity<Session>,
        kind: Kind,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self { session, kind }
    }
}

impl Render for FavoritesPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let _ = (&self.session, self.kind);
        div().p(px(24.)).child("not ported yet")
    }
}
