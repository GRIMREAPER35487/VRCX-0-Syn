//! The `instance-history` page. Stub: replaced by its port.

use gpui::{div, prelude::*, px, Context, Entity, Window};

use crate::session::Session;

pub struct InstanceHistoryPage {
    #[allow(dead_code)]
    session: Entity<Session>,
}

impl InstanceHistoryPage {
    pub fn new(session: Entity<Session>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self { session }
    }
}

impl Render for InstanceHistoryPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().p(px(24.)).child("instance-history: not ported yet")
    }
}
