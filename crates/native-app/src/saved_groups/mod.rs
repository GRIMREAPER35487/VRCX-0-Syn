//! The `favorite-groups` page (`SavedGroupFavoritesPage.tsx`): the local
//! collections of saved groups in a rail (create, select, delete) beside
//! the selected collection's group cards (open, remove from saved groups),
//! with a search over the names and ids.
//!
//! Data: `appSavedGroupFavoritesGet` (the snapshot) and, per saved group,
//! `groupProfileRepository.fetchGroupProfile({ includeRoles: false })`.
//! The web reloads on `SAVED_GROUP_FAVORITES_CHANGED_EVENT`; here a group
//! dialog that edits the collections calls [`notify_changed`] and the page
//! reloads the next time it is drawn.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{
    canvas, div, prelude::*, AnyElement, App, Context, Entity, FontWeight, KeyDownEvent,
    SharedString, Subscription, WeakEntity, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_application::social::VrchatGroupProfileInput;
use vrcx_0_contracts::{vrchat_api::VrchatResponse, SavedGroupFavoriteRemoveInput};
use vrcx_0_contracts::{SavedGroupCollectionCreateInput, SavedGroupCollectionDeleteInput};
use vrcx_0_native_kit::components::{
    icon, skeleton_box, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::layout::{Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuItem, Tooltip};
use vrcx_0_native_kit::page::{
    loading_state, page_body, page_scaffold, page_toolbar, page_toolbar_row, toolbar_actions,
    toolbar_refresh_button, toolbar_search_state, ToolbarSearch,
};
use vrcx_0_native_kit::panels::{ResizablePanelGroup, ResizableState, ToastKind};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_md, radius_sm, text, theme};
use vrcx_0_native_kit::tile::TileShell;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use crate::confusables::to_search_key;
use crate::entity::actions::{self, toast};
use crate::entity::json::response_json;
use crate::entity::modal::{confirm, Confirm};
use crate::entity::table_prefs::grid_columns;
use crate::entity::user::image_url;
use crate::revisions::{Seen, Topic, Visit};
use crate::session::Session;

type Host = Arc<DesktopRuntimeHostState>;

/// Bumped by [`notify_changed`]; the page reloads when it moved.
static REVISION: AtomicU64 = AtomicU64::new(0);

/// `window.dispatchEvent(new Event(SAVED_GROUP_FAVORITES_CHANGED_EVENT))`:
/// the page reloads its collections when it is next drawn.
pub fn notify_changed() {
    REVISION.fetch_add(1, Ordering::AcqRel);
}

/// How often the collections changed, for other views that list them.
pub(crate) fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

/// The group cards' minimum width and gap (`minmax(min(280px,100%),1fr)`,
/// `gap-3`).
const CARD_MIN: f32 = 280.;
const CARD_GAP: f32 = 12.;
/// How many group profiles are asked for at a time.
const PROFILE_CHUNK: usize = 4;

/// One `SavedGroupCollection`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Collection {
    id: String,
    name: String,
    group_ids: Vec<String>,
}

// ---------------------------------------------------------------- Helpers

/// `visibleGroupIds`: the collection's groups whose id or loaded name has
/// `query` (trimmed, case-insensitive); all of them without a query.
fn visible_group_ids(
    group_ids: &[String],
    names: &HashMap<String, String>,
    query: &str,
) -> Vec<String> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return group_ids.to_vec();
    }
    let name_query = to_search_key(&query);
    group_ids
        .iter()
        .filter(|id| {
            id.to_lowercase().contains(&query)
                || names
                    .get(id.as_str())
                    .is_some_and(|name| to_search_key(name).contains(&name_query))
        })
        .cloned()
        .collect()
}

/// `GroupCard`'s `groupCode`: `shortCode.discriminator`, or whichever exists.
fn group_code(short_code: &str, discriminator: &str) -> String {
    match (short_code, discriminator) {
        ("", "") => String::new(),
        (short, "") => short.to_string(),
        ("", disc) => disc.to_string(),
        (short, disc) => format!("{short}.{disc}"),
    }
}

/// The unique group ids over all collections, in first-seen order.
fn unique_group_ids(collections: &[Collection]) -> Vec<String> {
    let mut seen = HashSet::new();
    collections
        .iter()
        .flat_map(|c| c.group_ids.iter())
        .filter(|id| seen.insert(id.as_str()))
        .cloned()
        .collect()
}

/// The groups a load asks profiles for: every one, or those not held yet.
fn profiles_to_fetch<T>(ids: &[String], held: &HashMap<String, T>, all: bool) -> Vec<String> {
    ids.iter()
        .filter(|id| all || !held.contains_key(id.as_str()))
        .cloned()
        .collect()
}

/// `unwrapVrchatResponse` of the group request.
fn group_json(response: &VrchatResponse) -> Result<Value, String> {
    response_json(response, "VRChat group request failed")
}

/// `groupProfileRepository.fetchGroupProfile({ groupId, includeRoles: false })`.
async fn fetch_profile(h: Host, group_id: String) -> Result<Value, String> {
    let input = VrchatGroupProfileInput {
        group_id,
        include_roles: false,
    };
    let response = h.groups().get(input).await.map_err(|e| e.to_string())?;
    group_json(&response)
}

fn string_field(value: Option<&Value>, key: &str) -> String {
    value
        .and_then(|v| v.get(key))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

// ------------------------------------------------------------------- Page

pub struct SavedGroupsPage {
    session: Entity<Session>,
    search: Entity<InputState>,
    new_name: Entity<InputState>,
    split: Entity<ResizableState>,
    collections: Vec<Collection>,
    /// Group id to its loaded profile.
    profiles: HashMap<String, Value>,
    selected: String,
    query: String,
    creating: bool,
    /// Enter or Escape handled the new-collection field: its blur is not
    /// a commit (`skipBlurCommitRef`).
    skip_blur: bool,
    loading: bool,
    busy: bool,
    request: u64,
    /// The running load asks for every profile again, not only missing ones.
    refetching: bool,
    /// A group changed while loading: load once more after it.
    reload_pending: bool,
    /// The user the data was requested for.
    loaded_for: String,
    /// The saved collections changed on another screen.
    saved_seen: Seen,
    /// A saved group was edited, joined or left.
    groups_seen: Seen,
    /// The groups' profiles also change in VRChat.
    visit: Visit,
    /// The width of the cards' area, measured while drawing.
    content_width: f32,
    _subs: Vec<Subscription>,
}

impl SavedGroupsPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = toolbar_search_state(None, window, cx);
        let new_name = vrcx_0_native_kit::input::localized_input_state(
            "saved_group_favorites.new_collection",
            window,
            cx,
        );
        let split = cx.new(|_| ResizableState::new([24., 76.]).min_size(8.));
        let subs = vec![
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.subscribe_in(&search, window, |page, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    if page.query != value {
                        page.query = value;
                        cx.notify();
                    }
                }
            }),
            cx.subscribe_in(
                &new_name,
                window,
                |page, input, event: &InputEvent, _, cx| match event {
                    InputEvent::PressEnter { .. } if input.read(cx).is_composing() => {}
                    InputEvent::PressEnter { .. } => {
                        page.skip_blur = true;
                        page.create_collection(cx);
                    }
                    InputEvent::Change | InputEvent::Focus => page.skip_blur = false,
                    InputEvent::Blur => {
                        if page.skip_blur {
                            page.skip_blur = false;
                        } else if page.creating {
                            if page.new_name_text(cx).is_empty() {
                                page.cancel_create(cx);
                            } else {
                                page.create_collection(cx);
                            }
                        }
                    }
                },
            ),
        ];
        let mut page = Self {
            session,
            search,
            new_name,
            split,
            collections: Vec::new(),
            profiles: HashMap::new(),
            selected: String::new(),
            query: String::new(),
            creating: false,
            skip_blur: false,
            loading: true,
            busy: false,
            request: 0,
            refetching: false,
            reload_pending: false,
            loaded_for: String::new(),
            saved_seen: Seen::new(Topic::SavedGroups),
            groups_seen: Seen::new(Topic::Groups),
            visit: Visit::preloaded(Duration::from_secs(60)),
            content_width: 0.,
            _subs: subs,
        };
        page.on_session(cx);
        page
    }

    fn user_id(&self, cx: &App) -> String {
        let s = self.session.read(cx);
        if s.ready() {
            s.user_id.to_string()
        } else {
            String::new()
        }
    }

    /// `useEffect(load)` keyed by `currentUserId`.
    fn on_session(&mut self, cx: &mut Context<Self>) {
        let user = self.user_id(cx);
        if user != self.loaded_for {
            self.loaded_for = user;
            // A failed load must not leave the other account's list.
            self.collections.clear();
            self.profiles.clear();
            self.selected.clear();
            self.load(true, cx);
        }
    }

    /// Nothing to show yet: a reload leaves the controls usable.
    fn first_load(&self) -> bool {
        self.loading && self.collections.is_empty()
    }

    fn new_name_text(&self, cx: &App) -> String {
        self.new_name.read(cx).value().trim().to_string()
    }

    fn selected_collection(&self) -> Option<&Collection> {
        self.collections.iter().find(|c| c.id == self.selected)
    }

    /// The effect that keeps `selectedCollectionId` on a collection that
    /// exists, else the first.
    fn fix_selection(&mut self) {
        if self.selected_collection().is_none() {
            self.selected = self
                .collections
                .first()
                .map(|c| c.id.clone())
                .unwrap_or_default();
        }
    }

    /// `load`: the snapshot, then the saved groups' profiles, a few at a
    /// time: every one with `refetch`, else only those not shown yet.
    fn load(&mut self, refetch: bool, cx: &mut Context<Self>) {
        // A full load this one replaces is still owed.
        let refetch = refetch || (self.loading && self.refetching);
        self.refetching = refetch;
        self.reload_pending = false;
        self.request += 1;
        let request = self.request;
        let backend = self.session.read(cx).backend.clone();
        let (true, Some(backend)) = (!self.user_id(cx).is_empty(), backend) else {
            self.collections.clear();
            self.profiles.clear();
            self.selected.clear();
            self.loading = false;
            cx.notify();
            return;
        };
        self.loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let snapshot = backend
                .call(|h| {
                    h.local_data()
                        .saved_group_favorites_snapshot()
                        .map(|snapshot| {
                            snapshot
                                .collections
                                .into_iter()
                                .map(|c| Collection {
                                    id: c.id,
                                    name: c.name,
                                    group_ids: c.group_ids,
                                })
                                .collect::<Vec<_>>()
                        })
                        .map_err(|e| e.to_string())
                })
                .await;
            let collections = match snapshot {
                Some(Ok(collections)) => collections,
                other => {
                    let message = match other {
                        Some(Err(e)) => e,
                        _ => "The runtime stopped.".to_string(),
                    };
                    let _ = this.update(cx, |page, cx| {
                        if page.request == request {
                            page.loading = false;
                            toast(ToastKind::Error, message, cx);
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let ids = unique_group_ids(&collections);
            let wanted = this
                .update(cx, |page, cx| {
                    if page.request != request {
                        return None;
                    }
                    page.collections = collections;
                    page.profiles.retain(|id, _| ids.contains(id));
                    page.fix_selection();
                    cx.notify();
                    Some(profiles_to_fetch(&ids, &page.profiles, refetch))
                })
                .ok()
                .flatten();
            let Some(wanted) = wanted else {
                return;
            };
            // `Promise.allSettled`, a chunk at a time: each profile shows as
            // it arrives.
            for chunk in wanted.chunks(PROFILE_CHUNK) {
                let current = this
                    .update(cx, |page, _| page.request == request)
                    .unwrap_or(false);
                if !current {
                    return;
                }
                let pending: Vec<_> = chunk
                    .iter()
                    .map(|id| {
                        let group_id = id.clone();
                        (
                            id.clone(),
                            backend.call_async(
                                move |h| async move { fetch_profile(h, group_id).await },
                            ),
                        )
                    })
                    .collect();
                for (id, result) in pending {
                    let result = result.await;
                    let _ = this.update(cx, |page, cx| {
                        if page.request != request {
                            return;
                        }
                        if let Some(Ok(profile)) = result {
                            page.profiles.insert(id, profile);
                            cx.notify();
                        }
                    });
                }
            }
            let _ = this.update(cx, |page, cx| {
                if page.request == request {
                    page.loading = false;
                    if page.reload_pending {
                        page.load(true, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `mutate`: busy while `operation` runs, an error toast on failure,
    /// then the change event (a reload). `done` runs after a success.
    fn mutate(
        &mut self,
        operation: impl FnOnce(&DesktopRuntimeHostState) -> Result<(), String> + Send + 'static,
        done: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = backend.call(operation).await;
            let _ = this.update(cx, |page, cx| {
                page.busy = false;
                match result {
                    Some(Ok(())) => done(page, cx),
                    Some(Err(e)) => toast(ToastKind::Error, e, cx),
                    None => toast(ToastKind::Error, "The runtime stopped.", cx),
                }
                notify_changed();
                crate::revisions::bump(Topic::SavedGroups, cx);
                page.saved_seen.mark();
                // Only the collections changed here.
                page.load(false, cx);
            });
        })
        .detach();
    }

    /// `createCollection`.
    fn create_collection(&mut self, cx: &mut Context<Self>) {
        let name = self.new_name_text(cx);
        if name.is_empty() {
            return;
        }
        self.mutate(
            move |h| {
                h.local_data()
                    .saved_group_collection_create(SavedGroupCollectionCreateInput { name })
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            },
            |page, _| page.creating = false,
            cx,
        );
    }

    fn start_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_name
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.creating = true;
        self.skip_blur = false;
        self.new_name
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn cancel_create(&mut self, cx: &mut Context<Self>) {
        self.creating = false;
        cx.notify();
    }

    /// `removeFavorite`.
    fn remove_favorite(&mut self, group_id: String, cx: &mut Context<Self>) {
        self.mutate(
            move |h| {
                h.local_data()
                    .saved_group_favorite_remove(SavedGroupFavoriteRemoveInput { group_id })
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            },
            |_, _| {},
            cx,
        );
    }

    /// The delete `AlertDialog`: confirm, then
    /// `appSavedGroupCollectionDelete`.
    fn ask_delete(&mut self, collection_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(collection) = self
            .collections
            .iter()
            .find(|c| c.id == collection_id)
            .cloned()
        else {
            return;
        };
        let options = Confirm {
            details: String::new(),
            title: t("saved_group_favorites.delete_title", cx).to_string(),
            description: t_with(
                "saved_group_favorites.delete_description",
                &[
                    ("name", collection.name.clone()),
                    ("count", collection.group_ids.len().to_string()),
                ],
                cx,
            )
            .to_string(),
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: false,
        };
        let page = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                let _ = page.update(cx, |page, cx| {
                    let collection_id = collection.id;
                    page.mutate(
                        move |h| {
                            h.local_data()
                                .saved_group_collection_delete(SavedGroupCollectionDeleteInput {
                                    collection_id,
                                })
                                .map(|_| ())
                                .map_err(|e| e.to_string())
                        },
                        |_, _| {},
                        cx,
                    )
                });
            },
            window,
            cx,
        );
    }

    fn select(&mut self, collection_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.query.clear();
        self.selected = collection_id;
        cx.notify();
    }
}

// ---------------------------------------------------------------- Drawing

impl SavedGroupsPage {
    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let refresh = toolbar_refresh_button(
            "saved-groups-refresh",
            self.loading,
            false,
            move |_, cx| {
                let _ = page.update(cx, |p, cx| p.load(true, cx));
            },
            cx,
        );
        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(
                        div()
                            .ml_auto()
                            .child(ToolbarSearch::new("saved-groups-search", &self.search)),
                    )
                    .child(toolbar_actions().child(refresh)),
            )
            .into_any_element()
    }

    /// `GroupRailSection` for the local collections.
    fn rail(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .mb(px(4.))
            .text_size(px(text::SM))
            .line_height(px(text::SM_LINE))
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .child(icon("folder", 16., muted))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(t("saved_group_favorites.title", cx)),
                    )
                    .when(!self.collections.is_empty(), |el| {
                        el.child(
                            Badge::new(self.collections.len().to_string())
                                .variant(BadgeVariant::Outline),
                        )
                    }),
            );

        let mut list = div().flex().flex_col().gap(px(2.));
        if self.loading && self.collections.is_empty() {
            for i in 0..5u32 {
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .py(px(6.))
                        .opacity(0.7)
                        .child(skeleton_box(
                            ("saved-rail-skel-dot", i),
                            div().size(px(16.)).flex_none().rounded_full(),
                            cx,
                        ))
                        .child(skeleton_box(
                            ("saved-rail-skel-bar", i),
                            div().h(px(14.)).flex_1().rounded(radius_md()),
                            cx,
                        )),
                );
            }
        } else if self.collections.is_empty() {
            list = list.child(
                Empty::new(t("saved_group_favorites.empty_collections", cx))
                    .variant(EmptyVariant::Inline)
                    .description(t("saved_group_favorites.description", cx))
                    .min_h(px(96.))
                    .px(px(8.))
                    .py(px(16.)),
            );
        } else {
            for collection in &self.collections {
                list = list.child(self.rail_row(collection, cx));
            }
        }

        if self.creating {
            let page = cx.weak_entity();
            list = list.child(
                div()
                    .on_key_down(move |ev: &KeyDownEvent, _, cx| {
                        if ev.keystroke.key == "escape" {
                            let _ = page.update(cx, |p, cx| {
                                p.skip_blur = true;
                                p.cancel_create(cx);
                            });
                        }
                    })
                    .child(TextInput::new(&self.new_name).disabled(self.first_load())),
            );
        } else {
            let page = cx.weak_entity();
            list = list.child(
                Button::new(
                    "saved-rail-new",
                    t("saved_group_favorites.new_collection", cx),
                )
                .variant(ButtonVariant::Outline)
                .icon("plus")
                .disabled(self.first_load())
                .on_click(move |_, window, cx| {
                    let _ = page.update(cx, |p, cx| p.start_create(window, cx));
                }),
            );
        }

        div()
            .id("saved-groups-rail")
            .size_full()
            .smooth_scroll_y(window, cx)
            .p(px(8.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(header)
                    .child(list),
            )
            .into_any_element()
    }

    fn rail_row(&self, collection: &Collection, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let active = collection.id == self.selected;
        let id = collection.id.clone();
        let group = SharedString::from(format!("saved-rail-row-{id}"));
        let page = cx.weak_entity();
        let (select_page, delete_page) = (page.clone(), page);
        let (select_id, delete_id) = (id.clone(), id.clone());
        let selected_bg = p.get("state-selected-surface");
        let hover_bg = p.get("state-hover-surface");
        let menu = DropdownMenu::new(
            format!("saved-rail-menu-{id}"),
            Button::new(format!("saved-rail-more-{id}"), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconXs)
                .icon("ellipsis")
                .title(t("common.actions.configure", cx)),
        )
        .width(192.)
        .align(Align::End)
        .entry(
            MenuItem::new(t("common.actions.delete", cx))
                .destructive()
                .on_select(move |window, cx| {
                    let id = delete_id.clone();
                    let _ = delete_page.update(cx, |p, cx| p.ask_delete(&id, window, cx));
                }),
        );
        div()
            .group(group.clone())
            .flex()
            .w_full()
            .items_center()
            .gap(px(4.))
            .rounded(radius_md())
            .when(active, |el| el.bg(selected_bg))
            .when(!active, |el| el.hover(move |s| s.bg(hover_bg)))
            .child(
                div()
                    .id(SharedString::from(format!("saved-rail-pick-{id}")))
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(6.))
                    .cursor_pointer()
                    .on_click(move |_, window, cx| {
                        let id = select_id.clone();
                        let _ = select_page.update(cx, |p, cx| p.select(id, window, cx));
                    })
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .font_weight(FontWeight::MEDIUM)
                            .child(SharedString::from(collection.name.clone())),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                            .child(collection.group_ids.len().to_string()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .pr(px(4.))
                    .when(!active, |el| {
                        el.opacity(0.).group_hover(group, |style| style.opacity(1.))
                    })
                    .child(menu),
            )
            .into_any_element()
    }

    /// `SavedGroupFavoriteCard`: `GroupCard` with the actions menu.
    fn group_card(&self, group_id: &str, cx: &mut Context<Self>) -> AnyElement {
        let profile = self.profiles.get(group_id);
        let title = string_field(profile, "name");
        let name = if profile.is_some() {
            title.clone()
        } else {
            group_id.to_string()
        };
        let code = group_code(
            &string_field(profile, "shortCode"),
            &string_field(profile, "discriminator"),
        );
        let members = profile
            .and_then(|v| v.get("memberCount"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let description = string_field(profile, "description");
        let endpoint = self.session.read(cx).endpoint.clone();
        let icon_url = image_url(&string_field(profile, "iconUrl"), 128, &endpoint);
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");

        let fallback = || {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(icon("users-round", 20., muted))
        };
        let picture = div()
            .flex_none()
            .size(px(56.))
            .rounded(px(10.))
            .overflow_hidden()
            .bg(p.get("muted"))
            .child(if icon_url.is_empty() {
                fallback().into_any_element()
            } else {
                RemoteImage::new(icon_url)
                    .size_hint(56.)
                    .rounded(10.)
                    .fallback(fallback())
                    .into_any_element()
            });
        let member_badge = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(px(20.))
            .rounded(radius_sm())
            .bg(p.get("secondary"))
            .px(px(6.))
            .text_size(px(text::XS))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.get("secondary-foreground"))
            .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
            .child(icon("users", 12., p.get("secondary-foreground")))
            .child(members.to_string());
        let code_badge = (!code.is_empty()).then(|| {
            Tooltip::new(
                format!("saved-group-code-{group_id}"),
                div()
                    .flex()
                    .items_center()
                    .h(px(20.))
                    .max_w_full()
                    .min_w_0()
                    .rounded(radius_sm())
                    .border_1()
                    .border_color(p.get("border"))
                    .px(px(6.))
                    .text_size(px(text::XS))
                    .font_family("Consolas")
                    .child(div().min_w_0().truncate().child(code.clone())),
                code.clone(),
            )
        });
        let open_id = group_id.to_string();
        let open_title = title;
        let tile = TileShell::new(format!("saved-group-{group_id}"), false, cx)
            .flex()
            .items_start()
            .gap(px(12.))
            .p(px(12.))
            .pr(px(48.))
            .on_activate(move |window, cx| {
                actions::open_group((open_id.clone(), open_title.clone()), window, cx)
            })
            .child(picture)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(text::SM))
                                    .line_height(px(text::SM_LINE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(SharedString::from(name)),
                            )
                            .child(member_badge),
                    )
                    // In a row, the badge is as wide as its code.
                    .children(code_badge.map(|badge| div().flex().min_w_0().child(badge)))
                    .when(!description.is_empty(), |el| {
                        el.child(
                            div()
                                .min_w_0()
                                .text_size(px(text::XS))
                                .line_height(px(16.))
                                .text_color(muted)
                                .line_clamp(2)
                                .child(SharedString::from(description)),
                        )
                    }),
            );

        let page = cx.weak_entity();
        let remove_id = group_id.to_string();
        let actions_menu = DropdownMenu::new(
            format!("saved-group-menu-{group_id}"),
            Button::new(format!("saved-group-more-{group_id}"), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("more-horizontal")
                .disabled(self.busy)
                .title(t("common.actions.configure", cx)),
        )
        .width(192.)
        .align(Align::End)
        .entry(
            MenuItem::new(t("saved_group_favorites.remove", cx))
                .icon("trash-2")
                .destructive()
                .disabled(self.busy)
                .on_select(move |_, cx| {
                    let id = remove_id.clone();
                    let _ = page.update(cx, |p, cx| p.remove_favorite(id, cx));
                }),
        );
        div()
            .relative()
            .min_w_0()
            .child(div().size_full().min_w_0().child(tile))
            .child(
                div()
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .child(actions_menu),
            )
            .into_any_element()
    }

    /// The right panel's body: loading, no collection, empty or the cards.
    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.loading && self.collections.is_empty() {
            return loading_state(
                "saved-groups-loading",
                t("view.favorite.loading.loading_favorites_baseline", cx),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element();
        }
        let Some(collection) = self.selected_collection() else {
            return Empty::new(t("saved_group_favorites.empty_collections", cx))
                .variant(EmptyVariant::Panel)
                .icon("folder")
                .description(t("saved_group_favorites.description", cx))
                .into_any_element();
        };
        let names: HashMap<String, String> = self
            .profiles
            .iter()
            .map(|(id, v)| (id.clone(), string_field(Some(v), "name")))
            .collect();
        let visible = visible_group_ids(&collection.group_ids, &names, &self.query);
        if visible.is_empty() {
            let searching = !self.query.trim().is_empty();
            let empty = Empty::new(if searching {
                t("common.no_matching_records", cx)
            } else {
                t("saved_group_favorites.empty_group", cx)
            })
            .variant(EmptyVariant::Panel)
            .icon("users-round");
            return if searching {
                empty.description(t("view.favorite.label.try_a_different_search_term", cx))
            } else {
                empty
            }
            .into_any_element();
        }
        let width = if self.content_width > 0. {
            self.content_width
        } else {
            600.
        };
        let (cols, cell) = grid_columns(width, CARD_MIN, CARD_GAP);
        let mut rows = div().flex().flex_col().gap(px(CARD_GAP));
        let mut cards = visible.iter().peekable();
        while cards.peek().is_some() {
            let row: Vec<AnyElement> = cards
                .by_ref()
                .take(cols)
                .map(|id| {
                    div()
                        .w(px(cell))
                        .flex_none()
                        .child(self.group_card(id, cx))
                        .into_any_element()
                })
                .collect();
            rows = rows.child(div().flex().gap(px(CARD_GAP)).children(row));
        }
        rows.into_any_element()
    }

    fn content(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let header = div()
            .flex()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .mb(px(12.))
            .pl(px(2.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(2.))
                    .text_size(px(text::BASE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().truncate().child(match self.selected_collection() {
                        Some(c) => SharedString::from(c.name.clone()),
                        None => t("view.favorites.empty.no_group_selected", cx),
                    }))
                    .children(self.selected_collection().map(|c| {
                        div()
                            .truncate()
                            .text_size(px(text::XS))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(p.get("muted-foreground"))
                            .font_features(vrcx_0_native_kit::theme::text_features(&["tnum"]))
                            .child(c.group_ids.len().to_string())
                    })),
            );
        let page: WeakEntity<Self> = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                let width = css(bounds.size.width);
                let _ = page.update(cx, |page, cx| {
                    if (page.content_width - width).abs() > 0.5 {
                        page.content_width = width;
                        cx.notify();
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .px(px(20.))
            .pb(px(16.))
            .child(header)
            .child(
                div()
                    .id("saved-groups-scroll")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .smooth_scroll_y(window, cx)
                    .p(px(4.))
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .child(measure)
                            .child(self.body(cx)),
                    ),
            )
            .into_any_element()
    }
}

impl Render for SavedGroupsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The collections or a group changed on another screen, or the page
        // was opened again. Loading keeps what is shown.
        let saved = self.saved_seen.changed();
        let groups = self.groups_seen.changed();
        let reopened = self.visit.reopened() && !self.loading;
        // A group change during a load waits for it, so rounds don't stack.
        if reopened || (groups && !self.loading) {
            self.load(true, cx);
        } else {
            if saved {
                self.load(false, cx);
            }
            if groups {
                self.reload_pending = true;
            }
        }
        let toolbar = self.toolbar(cx);
        let rail = self.rail(window, cx);
        let content = self.content(window, cx);
        page_scaffold(false).pb_0().child(toolbar).child(
            page_body().gap(px(0.)).child(
                div().flex().flex_1().min_h_0().min_w_0().child(
                    ResizablePanelGroup::new("saved-group-favorites-splitter", &self.split)
                        .panel(rail)
                        .handle(true)
                        .panel(content)
                        .size_full(),
                ),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn search_matches_id_or_loaded_name() {
        let groups = ids(&["grp_AAA", "grp_bbb", "grp_ccc"]);
        let mut names = HashMap::new();
        names.insert("grp_bbb".to_string(), "Night Owls".to_string());
        assert_eq!(visible_group_ids(&groups, &names, "  "), groups);
        assert_eq!(visible_group_ids(&groups, &names, "aaa"), ["grp_AAA"]);
        assert_eq!(visible_group_ids(&groups, &names, " OWL "), ["grp_bbb"]);
        assert!(visible_group_ids(&groups, &names, "zzz").is_empty());
    }

    #[test]
    fn code_joins_short_code_and_discriminator() {
        assert_eq!(group_code("ABC", "1234"), "ABC.1234");
        assert_eq!(group_code("ABC", ""), "ABC");
        assert_eq!(group_code("", "1234"), "1234");
        assert_eq!(group_code("", ""), "");
    }

    #[test]
    fn grid_fits_whole_columns() {
        assert_eq!(grid_columns(600., 280., 12.).0, 2);
        assert_eq!(grid_columns(100., 280., 12.), (1, 100.));
        let (cols, cell) = grid_columns(1000., 280., 12.);
        assert_eq!(cols, 3);
        assert!((cell * 3. + 24. - 1000.).abs() < 0.01);
    }

    #[test]
    fn only_missing_profiles_unless_refetching() {
        let groups = ids(&["g1", "g2"]);
        let held = HashMap::from([("g1".to_string(), ())]);
        assert_eq!(profiles_to_fetch(&groups, &held, false), ["g2"]);
        assert_eq!(profiles_to_fetch(&groups, &held, true), groups);
    }

    #[test]
    fn unique_ids_keep_first_seen_order() {
        let collections = vec![
            Collection {
                id: "a".into(),
                name: "A".into(),
                group_ids: ids(&["g1", "g2"]),
            },
            Collection {
                id: "b".into(),
                name: "B".into(),
                group_ids: ids(&["g2", "g3"]),
            },
        ];
        assert_eq!(unique_group_ids(&collections), ["g1", "g2", "g3"]);
    }

    #[test]
    fn group_response_errors_use_the_api_message() {
        let ok = VrchatResponse {
            status: 200,
            data: r#"{"id":"grp_1"}"#.into(),
        };
        assert!(group_json(&ok).is_ok());
        let bad = VrchatResponse {
            status: 403,
            data: r#"{"error":{"message":"Nope"}}"#.into(),
        };
        assert_eq!(group_json(&bad), Err("Nope".to_string()));
    }
}
