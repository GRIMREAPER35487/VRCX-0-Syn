//! The `search` page. Stub: replaced by its port.

use gpui::{div, prelude::*, px, Context, Entity, Window};

use crate::session::Session;

pub struct SearchPage {
    #[allow(dead_code)]
    session: Entity<Session>,
}

impl SearchPage {
    pub fn new(session: Entity<Session>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self { session }
    }
}

impl Render for SearchPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().p(px(24.)).child("search: not ported yet")
    }
}
