//! `UserDialogWorldsTab` (`UserDialogDataTabs.tsx`), and the pieces the
//! data tabs share: `UserDialogSearchHeader` / `UserDialogSortSelect`
//! (`UserDialogSearchHeader.tsx`), `EntityList` (`UserDialogEntityList.tsx`)
//! with its world rows, `EntityListState` (`UserDialogEntityListState.tsx`)
//! and `filterRows` (`userDialogRows.ts`). The data is
//! `loadUserDialogTabData`'s `worlds` branch
//! (`worldProfileRepository.getAllWorldsByUser`).

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    canvas, div, prelude::*, AnyElement, App, Context, ElementId, Entity, FontWeight, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_contracts::vrchat_requests::{QueryOrder, ReleaseStatusFilter, WorldSearchSort};
use vrcx_0_native_kit::components::{alert, icon, spinner_sized, AlertVariant};
use vrcx_0_native_kit::entity_dialog::{auto_fill_columns, entity_dialog_tab_content};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::{EntityAvatar, EntityKind};
use vrcx_0_native_kit::layout::{user_facing_error, Empty};
use vrcx_0_native_kit::overlay::{hint_tooltip, Select};
use vrcx_0_native_kit::page::{
    toolbar_actions, toolbar_icon_button, toolbar_refresh_button, toolbar_search_state,
    toolbar_status, toolbar_views, ToolbarSearch,
};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{text, text_features, theme};

use super::{s, UserDialog};
use crate::dialogs::group::{cached, windowed_grid};
use crate::entity::actions::{open_world, WorldTarget};
use crate::entity::json::first_text;
use crate::entity::user::image_url;
use crate::revisions::{Seen, Topic};
use crate::session::Session;

// ------------------------------------------------------------ Shared

/// A child id of `id`.
pub(super) fn child_id(id: &'static str, part: &'static str) -> ElementId {
    (ElementId::Name(id.into()), part).into()
}

/// `UserDialogRemoteStatus` for one tab.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Status {
    Idle,
    Running,
    Ready,
    Error(String),
}

/// `row?.[key]` as the text `String(value || '')` gives.
fn value_text(row: &Value, key: &str) -> String {
    match row.get(key) {
        Some(Value::String(v)) => v.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(true)) => "true".into(),
        _ => String::new(),
    }
}

/// `filterRows`: the rows whose name, description, id or favorite group
/// holds the query.
pub(super) fn filter_rows(rows: &[Value], query: &str) -> Vec<Value> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return rows.to_vec();
    }
    const KEYS: [&str; 9] = [
        "displayName",
        "name",
        "worldName",
        "groupName",
        "avatarName",
        "authorName",
        "description",
        "id",
        "$favoriteGroup",
    ];
    rows.iter()
        .filter(|row| {
            KEYS.iter()
                .any(|k| value_text(row, k).to_lowercase().contains(&query))
        })
        .cloned()
        .collect()
}

/// `Number(row[a] ?? row[b] ?? … ?? 0) || 0`.
pub(super) fn count_of(row: &Value, keys: &[&str]) -> f64 {
    let value = keys
        .iter()
        .filter_map(|k| row.get(*k))
        .find(|v| !v.is_null());
    let n = match value {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.),
        Some(Value::String(v)) => v.trim().parse::<f64>().unwrap_or(0.),
        Some(Value::Bool(true)) => 1.,
        _ => 0.,
    };
    if n.is_finite() {
        n
    } else {
        0.
    }
}

/// `rows(...)` of a profile's own array, the first of `keys` that is one.
pub(super) fn first_array(profile: &Value, keys: &[&str]) -> Vec<Value> {
    keys.iter()
        .filter_map(|k| profile.get(*k).and_then(Value::as_array))
        .next()
        .cloned()
        .unwrap_or_default()
}

/// The response's JSON body, or the failure `unwrapVrchat*Response` throws.
pub(super) fn response_json(
    response: &vrcx_0_contracts::vrchat_api::VrchatResponse,
    what: &str,
) -> Result<Value, String> {
    if !(200..300).contains(&response.status) {
        return Err(format!(
            "VRChat request failed ({}): {what}",
            response.status
        ));
    }
    serde_json::from_str::<Value>(&response.data).map_err(|e| e.to_string())
}

/// `collectPages`: pages of `size` until one comes back short, at most 50.
pub(super) async fn collect_pages<F, Fut>(size: i32, mut fetch: F) -> Result<Vec<Value>, String>
where
    F: FnMut(i32, i32) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<Value>, String>>,
{
    let mut rows = Vec::new();
    for page in 0..50 {
        let next = fetch(size, page * size).await?;
        let short = (next.len() as i32) < size;
        rows.extend(next);
        if short {
            break;
        }
    }
    Ok(rows)
}

/// `UserDialogSortSelect`: a select of `labels` (min 144, max 224 wide).
pub(super) fn sort_select(
    id: &'static str,
    labels: Vec<SharedString>,
    selected: usize,
    disabled: bool,
    on_change: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let width = 176.;
    let select = Select::new(id, labels, selected, width)
        .disabled(disabled)
        .on_change(on_change);
    div().flex_none().child(select).into_any_element()
}

/// `UserDialogSearchHeader`: the views, the match count while searching,
/// the search field, and the refresh button then `actions`.
#[allow(clippy::too_many_arguments)]
pub(super) fn search_header(
    id: &'static str,
    views: Vec<AnyElement>,
    rows: usize,
    filtered: usize,
    query: &str,
    search: &Entity<InputState>,
    running: bool,
    on_refresh: impl Fn(&mut Window, &mut App) + 'static,
    actions: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let searching = !query.trim().is_empty();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .min_w_0()
        .gap(px(8.))
        .child(toolbar_views().flex_wrap().children(views))
        .when(searching, |el| {
            el.child(
                div()
                    .font_features(text_features(&["tnum"]))
                    .child(toolbar_status(format!("{filtered}/{rows}"), cx)),
            )
        })
        .child(ToolbarSearch::new(child_id(id, "search"), search))
        .child(
            toolbar_actions()
                .child(toolbar_refresh_button(
                    child_id(id, "refresh"),
                    running,
                    false,
                    on_refresh,
                    cx,
                ))
                .children(actions),
        )
        .into_any_element()
}

/// A search field whose text lands in `query`.
pub(super) fn search_input<V: 'static>(
    placeholder: &str,
    window: &mut Window,
    cx: &mut Context<V>,
    set: impl Fn(&mut V, String) + 'static,
) -> (Entity<InputState>, Subscription) {
    let state = toolbar_search_state(Some(placeholder), window, cx);
    let sub = cx.subscribe_in(
        &state,
        window,
        move |view, input, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                set(view, input.read(cx).value().to_string());
                cx.notify();
            }
        },
    );
    (state, sub)
}

/// `grid-cols-[repeat(auto-fill,minmax(<min>px,1fr))] items-start gap-<gap>`
/// of `cells`, measured as `EntityInfoGrid` does.
pub(super) fn auto_grid(
    id: impl Into<ElementId>,
    min: f32,
    gap: f32,
    cells: Vec<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = id.into();
    let width = window.use_keyed_state((id.clone(), "width"), cx, |_, _| 0f32);
    let columns = auto_fill_columns(*width.read(cx), min, gap);
    let measure = canvas(
        move |bounds, _, cx| {
            let w = css(bounds.size.width);
            if (w - *width.read(cx)).abs() > 0.5 {
                width.update(cx, |v, cx| {
                    *v = w;
                    cx.notify();
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();
    div()
        .id(id)
        .relative()
        .min_w_0()
        .child(
            div()
                .grid()
                .grid_cols(columns)
                .items_start()
                .gap(px(gap))
                .children(cells.into_iter().map(|cell| div().min_w_0().child(cell))),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top_0()
                .bottom_0()
                .child(measure),
        )
        .into_any_element()
}

/// `EntityListState`: the spinner while loading, the error, or the empty
/// block.
pub(super) fn entity_list_state(
    id: &'static str,
    empty_title: &str,
    loading: bool,
    error: &str,
    cx: &App,
) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    if loading {
        return div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .min_h(px(128.))
            .text_size(px(text::SM))
            .text_color(muted)
            .child(spinner_sized(child_id(id, "spinner"), 16., muted))
            .child(t("dialog.user.loading.loading", cx))
            .into_any_element();
    }
    if !error.is_empty() {
        let message = user_facing_error(error, &t("common.error.failed_to_load_data", cx));
        return alert("", message, AlertVariant::Destructive, cx).into_any_element();
    }
    Empty::new(empty_title.to_string())
        .description(t("common.no_matching_entries", cx))
        .bordered()
        .min_h(px(128.))
        .into_any_element()
}

/// `rowImage`: the first of the image fields, as a 128px image URL.
pub(super) fn row_image(row: &Value, endpoint: &str) -> String {
    for key in [
        "thumbnailImageUrl",
        "imageUrl",
        "iconUrl",
        "currentAvatarImageUrl",
    ] {
        let raw = s(Some(row), key);
        if !raw.is_empty() {
            return image_url(raw, 128, endpoint);
        }
    }
    String::new()
}

/// `openRow`'s id: `id`, `userId`, `worldId`, `avatarId`, `groupId`.
pub(super) fn row_id(row: &Value) -> String {
    first_text(
        ["id", "userId", "worldId", "avatarId", "groupId"]
            .iter()
            .map(|k| s(Some(row), k)),
    )
}

/// `summarizeEntityRow`: the first name field, `—` when none.
fn row_label(row: &Value) -> String {
    [
        "displayName",
        "name",
        "worldName",
        "groupName",
        "avatarName",
    ]
    .iter()
    .map(|k| s(Some(row), k))
    .find(|v| !v.is_empty())
    .unwrap_or("\u{2014}")
    .to_string()
}

/// `openRow(row, 'world')`.
pub(super) fn open_world_row(row: &Value, window: &mut Window, cx: &mut App) {
    let id = row_id(row);
    if id.is_empty() {
        return;
    }
    open_world(
        WorldTarget {
            target: id,
            title: s(Some(row), "name").to_string(),
            ..Default::default()
        },
        window,
        cx,
    );
}

/// `EntityList`'s `kind="world"` button: the thumbnail, the name with a
/// lock for private worlds, and the occupant count.
fn world_row(index: usize, row: &Value, endpoint: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let label = row_label(row);
    let private = s(Some(row), "releaseStatus") == "private";
    // In Community Labs: VRChat tags the world `system_labs`.
    let labs = row
        .get("tags")
        .and_then(Value::as_array)
        .is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some("system_labs")));
    let occupants = count_of(row, &["occupants", "userCount"]) as i64;
    let image = row_image(row, endpoint);
    let target = row.clone();

    let mut name = div().flex().items_center().min_w_0().gap(px(4.)).child(
        div()
            .min_w_0()
            .truncate()
            .text_size(px(text::SM))
            .line_height(px(text::SM_LINE))
            .font_weight(FontWeight::MEDIUM)
            .child(label),
    );
    if private {
        name = name.child(hint_tooltip(
            ("world-private", index),
            icon("lock", 14., p.get("muted-foreground")),
            t("dialog.world.tags.private", cx),
        ));
    } else if labs {
        name = name.child(hint_tooltip(
            ("world-labs", index),
            icon("flask-conical", 14., p.get("muted-foreground")),
            t("dialog.world.tags.labs", cx),
        ));
    }
    let mut text_col = div().flex_1().min_w_0().overflow_hidden().child(name);
    if occupants > 0 {
        text_col = text_col.child(hint_tooltip(
            ("world-occupants", index),
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .w_auto()
                .text_size(px(text::XS))
                .line_height(px(16.))
                .text_color(p.get("content-tertiary"))
                .font_features(text_features(&["tnum"]))
                .child(icon("users", 12., p.get("content-tertiary")))
                .child(occupants.to_string()),
            t("dialog.user.worlds.current_occupants", cx),
        ));
    }
    div()
        .id(("world-row", index))
        .flex()
        .items_center()
        .w_full()
        .min_w_0()
        .gap(px(10.))
        .px(px(8.))
        .py(px(6.))
        .rounded(vrcx_0_native_kit::theme::radius_lg())
        .text_color(p.get("foreground"))
        .cursor_pointer()
        .hover(move |s| s.bg(p.get("state-hover-surface")))
        .on_click(move |_, window, cx| open_world_row(&target, window, cx))
        .child(EntityAvatar::new(EntityKind::World, image))
        .child(text_col)
        .into_any_element()
}

/// `EntityList` with `kind="world"`; only the rows near the viewport are
/// built.
pub(super) fn world_list(
    id: &'static str,
    rows: &Rc<Vec<Value>>,
    loading: bool,
    error: &str,
    endpoint: &str,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if !error.is_empty() || rows.is_empty() {
        let title = t("dialog.user.empty.no_worlds", cx);
        return entity_list_state(id, &title, loading && error.is_empty(), error, cx);
    }
    let (rows, endpoint) = (rows.clone(), endpoint.to_string());
    windowed_grid(
        child_id(id, "grid"),
        rows.len(),
        Rc::default(),
        move |i, _, cx| world_row(i, &rows[i], &endpoint, cx),
        window,
        cx,
    )
}

// ------------------------------------------------------------ Worlds

/// `userDialogWorldSortingOptions`: label key, value.
const WORLD_SORTS: [(&str, WorldSearchSort); 5] = [
    ("dialog.user.worlds.sorting.name", WorldSearchSort::Name),
    (
        "dialog.user.worlds.sorting.updated",
        WorldSearchSort::Updated,
    ),
    (
        "dialog.user.worlds.sorting.created",
        WorldSearchSort::Created,
    ),
    (
        "dialog.user.worlds.sorting.favorites",
        WorldSearchSort::Favorites,
    ),
    (
        "dialog.user.worlds.sorting.popularity",
        WorldSearchSort::Popularity,
    ),
];

/// The matching rows with the revision and query they were found for.
type Shown = ((u64, String), Rc<Vec<Value>>);

/// The Worlds tab's state (`useUserDialogTabData`'s `worlds`).
pub(super) struct WorldsTab {
    session: Entity<Session>,
    user_id: String,
    is_me: bool,
    search: Entity<InputState>,
    query: String,
    sort: usize,
    descending: bool,
    status: Status,
    rows: Vec<Value>,
    /// `profile.worlds`: shown until the first load lands.
    fallback: Vec<Value>,
    loaded: bool,
    /// Bumped by each change of `rows` or `fallback`.
    revision: u64,
    /// The rows that match, by revision and query.
    shown: Option<Shown>,
    generation: u64,
    /// Your worlds edited or deleted elsewhere.
    seen: Seen,
    _subs: Vec<Subscription>,
}

impl WorldsTab {
    fn new(
        session: Entity<Session>,
        user_id: String,
        is_me: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t("dialog.user.action.search_worlds", cx).to_string();
        let (search, sub) = search_input(&placeholder, window, cx, |this: &mut Self, q| {
            this.query = q;
        });
        let mut this = Self {
            session,
            user_id,
            is_me,
            search,
            query: String::new(),
            // `useState('updated')`, `useState('descending')`.
            sort: 1,
            descending: true,
            status: Status::Idle,
            rows: Vec::new(),
            fallback: Vec::new(),
            loaded: false,
            revision: 0,
            shown: None,
            generation: 0,
            seen: Seen::new(Topic::Worlds),
            _subs: vec![sub],
        };
        this.load(cx);
        this
    }

    /// `loadTab('worlds', { force: true })`.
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
        let sort = WORLD_SORTS[self.sort].1;
        let order = if self.descending {
            QueryOrder::Descending
        } else {
            QueryOrder::Ascending
        };
        let release = if self.is_me {
            ReleaseStatusFilter::All
        } else {
            ReleaseStatusFilter::Public
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    collect_pages(100, |n, offset| {
                        let (h, user_id) = (Arc::clone(&h), user_id.clone());
                        async move {
                            let response = h
                                .worlds()
                                .list_by_user(user_id, n, offset, sort, order, release)
                                .await
                                .map_err(|e| e.to_string())?;
                            let json = response_json(&response, "worlds")?;
                            Ok(json
                                .as_array()
                                .map(|rows| {
                                    rows.iter().filter(|r| r.is_object()).cloned().collect()
                                })
                                .unwrap_or_default())
                        }
                    })
                    .await
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |tab, cx| {
                if tab.generation != generation {
                    return;
                }
                match result {
                    Ok(rows) => {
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

impl Render for WorldsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.seen.changed() && self.is_me {
            self.load(cx);
        }
        let this = cx.entity();
        let running = self.status == Status::Running;
        let error = match &self.status {
            Status::Error(e) => e.as_str(),
            _ => "",
        };
        let rows: &[Value] = if self.loaded || self.status == Status::Ready {
            &self.rows
        } else {
            &self.fallback
        };
        let total = rows.len();
        let mut slot = self.shown.take();
        let filtered = cached(
            &mut slot,
            (self.revision, self.query.clone()),
            |(_, query)| filter_rows(rows, query),
        );
        self.shown = slot;
        let endpoint = self.session.read(cx).endpoint.clone();

        let labels: Vec<SharedString> = WORLD_SORTS.iter().map(|(k, _)| t(k, cx)).collect();
        let sort = sort_select("user-worlds-sort", labels, self.sort, running, {
            let this = this.clone();
            move |i, _, cx| {
                this.update(cx, |tab, cx| {
                    if tab.sort != i {
                        tab.sort = i;
                        tab.load(cx);
                    }
                })
            }
        });
        let order_button = toolbar_icon_button(
            "user-worlds-order",
            if self.descending {
                "arrow-down-wide-narrow"
            } else {
                "arrow-up-narrow-wide"
            },
            t(
                if self.descending {
                    "dialog.user.worlds.order.descending"
                } else {
                    "dialog.user.worlds.order.ascending"
                },
                cx,
            ),
            false,
            running,
            false,
            {
                let this = this.clone();
                move |_, _, cx| {
                    this.update(cx, |tab, cx| {
                        tab.descending = !tab.descending;
                        tab.load(cx);
                    })
                }
            },
        )
        .into_any_element();
        let header = search_header(
            "user-worlds",
            vec![sort, order_button],
            total,
            filtered.len(),
            &self.query,
            &self.search,
            running,
            move |_, cx| this.update(cx, |tab, cx| tab.load(cx)),
            Vec::new(),
            cx,
        );
        let list = world_list(
            "user-worlds-list",
            &filtered,
            running,
            error,
            &endpoint,
            window,
            cx,
        );
        entity_dialog_tab_content("user-dialog-worlds", window, cx)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(header)
            .child(list)
    }
}

/// `UserDialogWorldsTab` for the dialog's user.
pub(super) fn worlds_tab(
    d: &mut UserDialog,
    window: &mut Window,
    cx: &mut Context<UserDialog>,
) -> AnyElement {
    let tab = match d.tab_views.worlds.clone() {
        Some(tab) => tab,
        None => {
            let (session, user_id, is_me) =
                (d.session.clone(), d.user_id.clone(), d.is_current_user(cx));
            let tab = cx.new(|cx| WorldsTab::new(session, user_id, is_me, window, cx));
            d.tab_views.worlds = Some(tab.clone());
            tab
        }
    };
    // `profile.worlds` stands in until the first load lands.
    if !tab.read(cx).loaded {
        let fallback = d
            .profile
            .as_ref()
            .map(|p| first_array(p, &["worlds", "$worlds", "recentWorlds"]))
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
