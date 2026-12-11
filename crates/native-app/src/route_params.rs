//! Route parameters (`?key=value` / router state in the web app): a caller
//! sets them with [`navigate_with`], and the page reads them once with
//! [`take`] when it next renders.

use std::collections::HashMap;

use gpui::{App, Global, Window};

/// Pending params per route key, waiting for that page to take them.
#[derive(Default)]
struct Pending(HashMap<String, HashMap<String, String>>);

impl Global for Pending {}

impl Pending {
    fn set(&mut self, route: &str, params: &[(&str, &str)]) {
        let map = params
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        self.0.insert(route.to_string(), map);
    }

    fn take(&mut self, route: &str) -> Option<HashMap<String, String>> {
        self.0.remove(route)
    }
}

/// `navigate({ pathname: route, search })`: stores `params` for `route`,
/// then switches the shell to it.
pub fn navigate_with(route: &str, params: &[(&str, &str)], window: &mut Window, cx: &mut App) {
    set(route, params, cx);
    crate::entity::actions::navigate(route.to_string(), window, cx);
}

/// Stores `params` for `route` without navigating (for a page that is
/// already shown, or a caller that navigates itself).
pub fn set(route: &str, params: &[(&str, &str)], cx: &mut App) {
    cx.default_global::<Pending>().set(route, params);
}

/// The params set for `route` since the page last took them, removing them.
pub fn take(route: &str, cx: &mut App) -> Option<HashMap<String, String>> {
    if !cx.has_global::<Pending>() {
        return None;
    }
    cx.global_mut::<Pending>().take(route)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_are_taken_once() {
        let mut pending = Pending::default();
        pending.set("instance-history", &[("userId", "usr_1")]);
        let params = pending.take("instance-history").unwrap();
        assert_eq!(params.get("userId").map(String::as_str), Some("usr_1"));
        assert!(pending.take("instance-history").is_none());
        assert!(pending.take("feed").is_none());
    }
}
