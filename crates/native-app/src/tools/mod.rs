//! The `tools` page (`ToolsPage.tsx`).
//!
//! Stub: being ported.

use gpui::{div, prelude::*, px, Context, Entity, Window};

use crate::session::Session;

pub struct ToolsPage {
    session: Entity<Session>,
}

impl ToolsPage {
    pub fn new(session: Entity<Session>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self { session }
    }
}

impl Render for ToolsPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.session;
        div().p(px(24.)).child("not ported yet")
    }
}

/// A tool whose action is not a route or a dialog (`app-api`: the folder
/// openers; anything else the tools page runs itself), from the nav.
pub fn run_app_api(
    session: &Entity<Session>,
    tool_key: &str,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let _ = (session, tool_key, window, cx);
}
