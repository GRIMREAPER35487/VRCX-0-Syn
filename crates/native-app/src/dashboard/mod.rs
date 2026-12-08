//! The `dashboard-<id>` pages (`DashboardPage.tsx`).
//!
//! Stub: being ported.

use gpui::{div, prelude::*, px, Context, Entity, Window};

use crate::session::Session;

pub struct DashboardPage {
    session: Entity<Session>,
}

impl DashboardPage {
    pub fn new(session: Entity<Session>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self { session }
    }

    /// The route's dashboard id, set before each render.
    pub fn set_dashboard(&mut self, id: &str, cx: &mut Context<Self>) {
        let _ = (id, cx);
    }
}

impl Render for DashboardPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.session;
        div().p(px(24.)).child("not ported yet")
    }
}
