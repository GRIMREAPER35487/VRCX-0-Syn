//! The `player-list` page. Stub: replaced by its port.

use gpui::{div, prelude::*, px, Context, Entity, Window};

use crate::session::Session;

pub struct PlayerListPage {
    #[allow(dead_code)]
    session: Entity<Session>,
}

impl PlayerListPage {
    pub fn new(session: Entity<Session>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self { session }
    }
}

impl Render for PlayerListPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().p(px(24.)).child("player-list: not ported yet")
    }
}
