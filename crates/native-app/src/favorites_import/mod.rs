//! The favorites import page (`FavoriteImportPage.tsx`), routed as `favorite-import-<kind>`.
//!
//! Stub: being ported.

use gpui::{div, prelude::*, px, Context, Entity, Window};

use crate::session::Session;

pub struct FavoriteImportPage {
    session: Entity<Session>,
}

impl FavoriteImportPage {
    pub fn new(session: Entity<Session>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self { session }
    }

    /// The route's `:kind` (`friend`, `world` or `avatar`).
    pub fn set_kind(&mut self, kind: &str, cx: &mut Context<Self>) {
        let _ = (kind, cx);
    }
}

impl Render for FavoriteImportPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.session;
        div().p(px(24.)).child("not ported yet")
    }
}
