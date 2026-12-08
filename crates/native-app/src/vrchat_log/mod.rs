//! The `tool-vrchat-log` page (`VrchatLogPage.tsx`).
//!
//! Stub: being ported.

use gpui::{div, prelude::*, px, Context, Entity, Window};

use crate::session::Session;

pub struct VrchatLogPage {
    session: Entity<Session>,
}

impl VrchatLogPage {
    pub fn new(session: Entity<Session>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self { session }
    }
}

impl Render for VrchatLogPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.session;
        div().p(px(24.)).child("not ported yet")
    }
}
