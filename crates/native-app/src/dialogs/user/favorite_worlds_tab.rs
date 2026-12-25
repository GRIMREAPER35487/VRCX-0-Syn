//! `UserDialogFavoriteWorldsTab` (`UserDialogDataTabs.tsx`) and
//! `FavoriteWorldGroups` (`UserDialogFavoriteWorldGroups.tsx`). The data is
//! `loadUserDialogTabData`'s `favorite-worlds` branch: the user's world
//! favorite groups, then each group's worlds.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{prelude::*, AnyElement, Context, Entity, SharedString, Subscription, Window};
use gpui_component::input::InputState;
use serde_json::{json, Value};
use vrcx_0_native_kit::components::Tabs;
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::theme;

use super::worlds_tab::{
    collect_pages, entity_list_state, filter_rows, first_array, response_json, search_header,
    search_input, world_list, Status,
};
use super::{s, UserDialog};
use crate::dialogs::group::cached;
use crate::session::Session;

/// One group's tab: its key, label, visibility and rows.
struct GroupView {
    key: String,
    label: String,
    visibility: String,
    limit: f64,
    rows: Rc<Vec<Value>>,
}

/// The groups and the rows that match the query.
struct Shown {
    groups: Vec<GroupView>,
    filtered: Rc<Vec<Value>>,
}

/// `favoriteGroupLimit`.
fn group_limit(group: &Value) -> f64 {
    ["capacity", "maxFavorites", "max_favorites", "limit", "max"]
        .iter()
        .filter_map(|k| group.get(*k))
        .find(|v| !v.is_null())
        .and_then(|v| match v {
            Value::Number(n) => n.as_f64(),
            Value::String(t) => t.trim().parse().ok(),
            _ => None,
        })
        .filter(|n| n.is_finite() && *n > 0.)
        .unwrap_or(0.)
}

/// `groupedRows`.
fn grouped(groups: &[Value], rows: &[Value]) -> Vec<GroupView> {
    if !groups.is_empty() {
        return groups
            .iter()
            .map(|g| {
                let name = s(Some(g), "name");
                let label = [s(Some(g), "displayName"), name]
                    .into_iter()
                    .find(|v| !v.is_empty())
                    .unwrap_or("")
                    .to_string();
                GroupView {
                    key: name.to_string(),
                    visibility: s(Some(g), "visibility").to_string(),
                    limit: group_limit(g),
                    rows: Rc::new(
                        rows.iter()
                            .filter(|w| {
                                s(Some(w), "$favoriteGroupKey") == name
                                    || s(Some(w), "$favoriteGroup") == label
                            })
                            .cloned()
                            .collect(),
                    ),
                    label,
                }
            })
            .collect();
    }
    let mut out: Vec<GroupView> = Vec::new();
    for world in rows {
        let key = match s(Some(world), "$favoriteGroup") {
            "" => "Favorites".to_string(),
            k => k.to_string(),
        };
        match out.iter_mut().find(|g| g.key == key) {
            Some(g) => Rc::make_mut(&mut g.rows).push(world.clone()),
            None => out.push(GroupView {
                label: key.clone(),
                key,
                visibility: String::new(),
                limit: 0.,
                rows: Rc::new(vec![world.clone()]),
            }),
        }
    }
    out
}

pub(super) struct FavoriteWorldsTab {
    session: Entity<Session>,
    user_id: String,
    search: Entity<InputState>,
    query: String,
    status: Status,
    groups: Vec<Value>,
    rows: Vec<Value>,
    fallback: Vec<Value>,
    loaded: bool,
    /// Bumped by each change of `rows`, `groups` or `fallback`.
    revision: u64,
    /// What is shown, by revision and query.
    shown: Option<((u64, String), Rc<Shown>)>,
    active: String,
    generation: u64,
    _subs: Vec<Subscription>,
}

impl FavoriteWorldsTab {
    fn new(
        session: Entity<Session>,
        user_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t("dialog.user.action.search_favorite_worlds", cx).to_string();
        let (search, sub) = search_input(&placeholder, window, cx, |this: &mut Self, q| {
            this.query = q;
        });
        let mut this = Self {
            session,
            user_id,
            search,
            query: String::new(),
            status: Status::Idle,
            groups: Vec::new(),
            rows: Vec::new(),
            fallback: Vec::new(),
            loaded: false,
            revision: 0,
            shown: None,
            active: String::new(),
            generation: 0,
            _subs: vec![sub],
        };
        this.load(cx);
        this
    }

    /// `loadTab('favorite-worlds', { force: true })`.
    fn load(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let Some(backend) = self.session.read(cx).backend.clone() else {
            self.status = Status::Error("not signed in".into());
            return;
        };
        self.status = Status::Running;
        cx.notify();
        let user_id = self.user_id.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let all_groups = collect_pages(50, |n, offset| {
                        let (h, owner) = (Arc::clone(&h), user_id.clone());
                        async move {
                            let r = h
                                .vrchat_remote()
                                .favorite_groups(n, offset, owner)
                                .await
                                .map_err(|e| e.to_string())?;
                            let json = response_json(&r, "favorite/groups")?;
                            Ok(json.as_array().cloned().unwrap_or_default())
                        }
                    })
                    .await?;
                    let world_groups: Vec<Value> = all_groups
                        .into_iter()
                        .filter(|g| {
                            g.get("type").and_then(Value::as_str) == Some("world")
                                && g.get("name").is_some_and(Value::is_string)
                        })
                        .collect();
                    let mut rows = Vec::new();
                    for group in &world_groups {
                        let name = s(Some(group), "name").to_string();
                        let label = match s(Some(group), "displayName") {
                            "" => name.clone(),
                            l => l.to_string(),
                        };
                        // `Promise.allSettled`: a failed group adds nothing.
                        let worlds = collect_pages(300, |n, offset| {
                            let (h, owner, tag) = (Arc::clone(&h), user_id.clone(), name.clone());
                            async move {
                                let r = h
                                    .vrchat_remote()
                                    .favorite_worlds(n, offset, owner.clone(), owner, tag)
                                    .await
                                    .map_err(|e| e.to_string())?;
                                let json = response_json(&r, "worlds/favorites")?;
                                Ok(json
                                    .as_array()
                                    .map(|a| a.iter().filter(|r| r.is_object()).cloned().collect())
                                    .unwrap_or_default())
                            }
                        })
                        .await
                        .unwrap_or_default();
                        for mut world in worlds {
                            if let Some(obj) = world.as_object_mut() {
                                obj.insert("$favoriteGroup".into(), json!(label));
                                obj.insert("$favoriteGroupKey".into(), json!(name));
                            }
                            rows.push(world);
                        }
                    }
                    Ok::<(Vec<Value>, Vec<Value>), String>((world_groups, rows))
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |tab, cx| {
                if tab.generation != generation {
                    return;
                }
                match result {
                    Ok((groups, rows)) => {
                        tab.groups = groups;
                        tab.rows = rows;
                        tab.revision += 1;
                        tab.loaded = true;
                        tab.status = Status::Ready;
                    }
                    Err(e) => tab.status = Status::Error(e),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for FavoriteWorldsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let running = self.status == Status::Running;
        let error = match &self.status {
            Status::Error(e) => e.clone(),
            _ => String::new(),
        };
        let rows: &[Value] = if self.loaded || self.status == Status::Ready {
            &self.rows
        } else {
            &self.fallback
        };
        let total = rows.len();
        let mut slot = self.shown.take();
        let shown = cached(
            &mut slot,
            (self.revision, self.query.clone()),
            |(_, query)| Shown {
                groups: grouped(&self.groups, rows),
                filtered: Rc::new(filter_rows(rows, query)),
            },
        );
        self.shown = slot;
        let (groups, filtered) = (&shown.groups, &shown.filtered);
        let searching = !self.query.trim().is_empty();
        let endpoint = self.session.read(cx).endpoint.clone();
        if !groups.is_empty() && !groups.iter().any(|g| g.key == self.active) {
            self.active = groups[0].key.clone();
        }
        let show_groups = !searching && !running && error.is_empty() && !groups.is_empty();

        let mut views = Vec::new();
        if show_groups {
            let active = groups
                .iter()
                .position(|g| g.key == self.active)
                .unwrap_or(0);
            let labels: Vec<SharedString> = groups
                .iter()
                .map(|g| {
                    // The count and limit are one text here: the kit's tab
                    // count is a bare number.
                    if g.limit > 0. {
                        format!("{} {}/{}", g.label, g.rows.len(), g.limit as i64).into()
                    } else {
                        SharedString::from(g.label.clone())
                    }
                })
                .collect();
            let keys: Vec<String> = groups.iter().map(|g| g.key.clone()).collect();
            let tabs = Tabs::new("user-favorite-worlds-groups", labels)
                .icons(groups.iter().map(|g| {
                    if !g.visibility.is_empty() && g.visibility != "public" {
                        "lock"
                    } else {
                        ""
                    }
                }))
                .counts(
                    groups
                        .iter()
                        .map(|g| (g.limit <= 0.).then_some(g.rows.len())),
                )
                .selected(active)
                .on_select({
                    let this = this.clone();
                    move |i, _, cx| {
                        this.update(cx, |tab, cx| {
                            tab.active = keys[i].clone();
                            cx.notify();
                        })
                    }
                });
            views.push(tabs.into_any_element());
        }
        let header = search_header(
            "user-favorite-worlds",
            views,
            total,
            filtered.len(),
            &self.query,
            &self.search,
            running,
            move |_, cx| this.update(cx, |tab, cx| tab.load(cx)),
            Vec::new(),
            cx,
        );
        let body = if show_groups {
            let group = groups.iter().find(|g| g.key == self.active);
            let empty = Rc::default();
            world_list(
                "user-favorite-worlds-list",
                group.map_or(&empty, |g| &g.rows),
                false,
                "",
                &endpoint,
                window,
                cx,
            )
        } else if total == 0 || !error.is_empty() || (searching && filtered.is_empty()) {
            let title = t("dialog.user.empty.no_worlds", cx);
            entity_list_state(
                "user-favorite-worlds-state",
                &title,
                running && error.is_empty(),
                &error,
                cx,
            )
        } else {
            // Without a query every row is in `filtered`.
            world_list(
                "user-favorite-worlds-list",
                filtered,
                running,
                &error,
                &endpoint,
                window,
                cx,
            )
        };
        let _ = theme(cx);
        entity_dialog_tab_content("user-dialog-favorite-worlds", window, cx)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(header)
            .child(body)
    }
}

/// `UserDialogFavoriteWorldsTab` for the dialog's user.
pub(super) fn favorite_worlds_tab(
    d: &mut UserDialog,
    window: &mut Window,
    cx: &mut Context<UserDialog>,
) -> AnyElement {
    let tab = match d.tab_views.favorite_worlds.clone() {
        Some(tab) => tab,
        None => {
            let (session, user_id) = (d.session.clone(), d.user_id.clone());
            let tab = cx.new(|cx| FavoriteWorldsTab::new(session, user_id, window, cx));
            d.tab_views.favorite_worlds = Some(tab.clone());
            tab
        }
    };
    // `profile.favoriteWorlds` stands in until the first load lands.
    if !tab.read(cx).loaded {
        let fallback = d
            .profile
            .as_ref()
            .map(|p| first_array(p, &["favoriteWorlds", "$favoriteWorlds"]))
            .unwrap_or_default();
        tab.update(cx, |tab, _| {
            if tab.fallback != fallback {
                tab.fallback = fallback;
                tab.revision += 1;
            }
        });
    }
    tab.into_any_element()
}
