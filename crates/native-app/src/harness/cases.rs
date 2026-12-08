//! The harness cases: every route, every settings tab, the login page, the
//! notification center, every dialog in [`DIALOGS`], and a few routes again
//! at other zoom levels.

use gpui::{App, Entity, Window};

use crate::session::Session;

/// Opens one dialog on the fixture session.
pub type Opener = fn(&Entity<Session>, &mut Window, &mut App);

#[derive(Clone, Copy)]
pub enum Case {
    /// A main-area route (`app_window::ROUTES`).
    Route(&'static str),
    /// A settings tab (`settings::manifest::TABS`).
    SettingsTab(&'static str),
    /// The signed-out login page.
    Login,
    /// The notification center drawer over the feed.
    NotificationCenter,
    /// A dialog from [`DIALOGS`], over the feed.
    Dialog(&'static str, Opener),
    /// A route at a page zoom level (percent).
    Zoomed(&'static str, i64),
}

impl Case {
    pub fn name(&self) -> String {
        match self {
            Case::Route(route) => format!("route:{route}"),
            Case::SettingsTab(tab) => format!("settings:{tab}"),
            Case::Login => "login".into(),
            Case::NotificationCenter => "notification-center".into(),
            Case::Dialog(name, _) => format!("dialog:{name}"),
            Case::Zoomed(route, level) => format!("zoom{level}:{route}"),
        }
    }
}

/// Every dialog the harness opens, with an opener that needs only the
/// fixture session. Dialogs for an entity open on the fixture's records.
pub const DIALOGS: &[(&str, Opener)] = &[
    ("about", |s, w, cx| {
        crate::dialogs::system::open_about(s, w, cx)
    }),
    ("custom-nav", |s, w, cx| {
        crate::dialogs::custom_nav::open(s, w, cx)
    }),
    ("open-source", |_, w, cx| {
        crate::dialogs::system::open_open_source_notice(w, cx)
    }),
    ("direct-access", |_, w, cx| {
        crate::entity::actions::direct_access(String::new(), w, cx)
    }),
];

/// Every case, in run order.
pub fn all() -> Vec<Case> {
    let mut cases: Vec<Case> = crate::app_window::ROUTES
        .iter()
        .map(|route| Case::Route(route))
        .collect();
    cases.extend(
        crate::settings::manifest::TABS
            .iter()
            .map(|(id, _)| Case::SettingsTab(id)),
    );
    cases.push(Case::Login);
    cases.push(Case::NotificationCenter);
    cases.extend(DIALOGS.iter().map(|(name, open)| Case::Dialog(name, *open)));
    for level in [50, 150, 200] {
        cases.push(Case::Zoomed("feed", level));
        cases.push(Case::Zoomed("settings", level));
    }
    cases
}

/// The cases `--only` keeps, with their indexes in [`all`].
pub fn selected(only: Option<&str>) -> Vec<(usize, Case)> {
    all()
        .into_iter()
        .enumerate()
        .filter(|(_, case)| only.is_none_or(|text| case.name().contains(text)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn case_names_are_unique() {
        let names: Vec<String> = all().iter().map(Case::name).collect();
        let unique: HashSet<&String> = names.iter().collect();
        assert_eq!(unique.len(), names.len());
    }

    #[test]
    fn only_filters_by_name_and_keeps_indexes() {
        let picked = selected(Some("settings:"));
        assert!(!picked.is_empty());
        assert!(picked
            .iter()
            .all(|(_, c)| c.name().starts_with("settings:")));
        let all = all();
        for (i, case) in &picked {
            assert_eq!(all[*i].name(), case.name());
        }
    }
}
