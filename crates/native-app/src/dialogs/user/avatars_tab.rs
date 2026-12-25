//! `UserDialogAvatarsTab` (`UserDialogDataTabs.tsx`). The data is
//! `loadUserDialogTabData`'s `avatars` branch: the signed-in user's own
//! avatars (`myAvatarRepository.getMyAvatars`) or licensed avatars
//! (`vrchatEconomyRepository.getLicensedAvatars`), and for another user the
//! avatars their id finds at the avatar search provider
//! (`avatarSearchProviderRepository`), kept when `authorId` is the user's.
//! The sort (`UserDialogAvatarSort`) and release filter apply to the own
//! avatars only (`userDialogAvatarSortingOptions`,
//! `userDialogAvatarReleaseStatusOptions`; `sortAvatarRows`).

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription,
    Window,
};
use gpui_component::input::InputState;
use serde_json::{json, Value};
use vrcx_0_native_kit::components::icon;
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::{EntityAvatar, EntityKind};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{toolbar_segmented, SegmentOption};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

use super::worlds_tab::{
    child_id, entity_list_state, filter_rows, first_array, row_id, row_image, search_header,
    search_input, sort_select, Status,
};
use super::{s, UserDialog};
use crate::dialogs::group::{cached, windowed_grid};
use crate::entity::actions::{open_avatar, AvatarTarget};
use crate::revisions::{Seen, Topic};
use crate::search::requests::{normalize_avatar_items, provider_search_url};
use crate::session::Session;

type Host = Arc<DesktopRuntimeHostState>;

/// `AVTRDB_AVATAR_SEARCH_URL`.
const DEFAULT_PROVIDER: &str = "https://api.avtrdb.com/v3/avatar/search/vrcx";
/// `USER_DIALOG_AVATAR_SORT_CONFIG_KEY`.
const SORT_CONFIG_KEY: &str = "UserDialogAvatarSort";
/// `getLicensedAvatars`' page size and the page cap of `collectPages`.
const LICENSED_PAGE_SIZE: i32 = 100;
const LICENSED_MAX_PAGES: i32 = 40;

/// `userDialogAvatarSortingOptions`: label key, value.
const AVATAR_SORTS: [(&str, &str); 3] = [
    ("dialog.user.avatars.sort_by_name", "name"),
    ("dialog.user.avatars.sort_by_update", "update"),
    ("dialog.user.avatars.sort_by_uploaded", "createdAt"),
];

/// `userDialogAvatarReleaseStatusOptions`: label key, value.
const RELEASE_STATUSES: [(&str, &str); 4] = [
    ("dialog.user.avatars.all", "all"),
    ("dialog.user.avatars.public", "public"),
    ("dialog.user.avatars.private", "private"),
    ("dialog.user.avatars.licensed", "licensed"),
];

/// `normalizeUserDialogAvatarSort`: the index of a stored sort, else name.
fn sort_index(value: &str) -> usize {
    AVATAR_SORTS
        .iter()
        .position(|(_, v)| *v == value.trim())
        .unwrap_or(0)
}

/// `String(row.a || row.b || '')`.
fn text_of(row: &Value, a: &str, b: &str) -> String {
    [a, b]
        .iter()
        .filter_map(|k| row.get(*k).and_then(Value::as_str))
        .find(|v| !v.is_empty())
        .unwrap_or("")
        .to_string()
}

/// `sortAvatarRows`: by name, or newest update or upload first.
pub(super) fn sort_avatar_rows(rows: &mut [Value], sort: &str) {
    match sort {
        "update" => rows.sort_by(|l, r| {
            text_of(r, "updated_at", "updatedAt").cmp(&text_of(l, "updated_at", "updatedAt"))
        }),
        "createdAt" => rows.sort_by(|l, r| {
            text_of(r, "created_at", "createdAt").cmp(&text_of(l, "created_at", "createdAt"))
        }),
        _ => rows.sort_by_cached_key(|row| s(Some(row), "name").to_lowercase()),
    }
}

/// `normalizeProviderList` followed by the selection `getConfig` makes:
/// the provider to search with, `None` when the database is off.
fn selected_provider(enabled: bool, list: &str, selected: &str) -> Option<String> {
    let mut parsed: Vec<String> =
        serde_json::from_str(list).unwrap_or_else(|_| vec![DEFAULT_PROVIDER.to_string()]);
    let selected = selected.trim().to_string();
    if !selected.is_empty() && !parsed.contains(&selected) {
        parsed.push(selected.clone());
    }
    let mut providers: Vec<String> = Vec::new();
    for value in &parsed {
        let value = value.trim();
        let value = match value {
            "" | "https://avtr.just-h.party/vrcx_search.php" => continue,
            "https://api.avtrdb.com/v1/avatar/search/vrcx"
            | "https://api.avtrdb.com/v2/avatar/search/vrcx" => DEFAULT_PROVIDER,
            other => other,
        };
        if !providers.iter().any(|p| p == value) {
            providers.push(value.to_string());
        }
    }
    let provider = if providers.contains(&selected) {
        selected
    } else {
        providers.first().cloned().unwrap_or_default()
    };
    (enabled && !providers.is_empty() && !provider.is_empty()).then_some(provider)
}

/// `getMyAvatars`: the signed-in user's avatars.
async fn fetch_own(h: Host, current_avatar: String, swap_time: f64) -> Result<Vec<Value>, String> {
    let input = serde_json::from_value(json!({
        "currentAvatarId": current_avatar,
        "previousAvatarSwapTime": swap_time,
    }))
    .map_err(|e| e.to_string())?;
    let rows = h
        .avatars()
        .my_avatars(input)
        .await
        .map_err(|e| e.to_string())?;
    let rows = serde_json::to_value(&rows).map_err(|e| e.to_string())?;
    Ok(rows
        .as_array()
        .map(|rows| rows.iter().filter(|r| r.is_object()).cloned().collect())
        .unwrap_or_default())
}

/// `getLicensedAvatars`: the licensed avatars, paged, each marked
/// `$licensed`.
async fn fetch_licensed(h: Host) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for page in 0..LICENSED_MAX_PAGES {
        let response = h
            .vrchat_remote()
            .licensed_avatars(LICENSED_PAGE_SIZE, page * LICENSED_PAGE_SIZE)
            .await
            .map_err(|e| e.to_string())?;
        let json =
            crate::entity::json::response_json(&response, "VRChat licensed avatar request failed")?;
        let rows = json.as_array().cloned().unwrap_or_default();
        let count = rows.len();
        for mut row in rows.into_iter().filter(Value::is_object) {
            if let Some(map) = row.as_object_mut() {
                map.insert("$licensed".into(), Value::Bool(true));
            }
            out.push(row);
        }
        if (count as i32) < LICENSED_PAGE_SIZE {
            break;
        }
    }
    Ok(out)
}

/// `avatarSearchProviderRepository.getConfig` and `search`: the avatars
/// the selected provider finds for `query`, normalized; none when the
/// avatar database is off or has no provider.
pub(crate) async fn provider_search(h: Host, query: String) -> Result<Vec<Value>, String> {
    let enabled = h.config_bool("avatarRemoteDatabase", true);
    let list = h.config_string(
        "avatarRemoteDatabaseProviderList",
        &json!([DEFAULT_PROVIDER]).to_string(),
    );
    let selected = h.config_string("avatarRemoteDatabaseProvider", "");
    let Some(provider) = selected_provider(enabled, &list, &selected) else {
        return Ok(Vec::new());
    };
    let response = h
        .external_api()
        .avatar_search(provider_search_url(&provider, &query))
        .await
        .map_err(|e| e.to_string())?;
    if response.status != 200 {
        return Err(format!("Avatar search failed ({})", response.status));
    }
    let Some(items) = response.avatars else {
        return Err("Avatar provider returned an unsupported response.".into());
    };
    Ok(normalize_avatar_items(&items))
}

/// Another user's avatars from the search provider.
async fn fetch_provider(h: Host, user_id: String) -> Result<Vec<Value>, String> {
    Ok(provider_search(h, user_id.clone())
        .await?
        .into_iter()
        .filter(|avatar| s(Some(avatar), "authorId") == user_id)
        .collect())
}

/// `EntityList`'s `kind="avatar"` button: the thumbnail, the name and the
/// description unless it repeats the name (`entityDescriptionSubtitle`).
fn avatar_row(index: usize, row: &Value, endpoint: &str, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let name = s(Some(row), "name");
    let label = if name.is_empty() {
        "\u{2014}".to_string()
    } else {
        name.to_string()
    };
    let description = s(Some(row), "description");
    let subtitle =
        (!description.is_empty() && description != name).then(|| description.to_string());
    let image = row_image(row, endpoint);
    let target = row.clone();

    let mut name_row = div().flex().items_center().min_w_0().gap(px(4.)).child(
        div()
            .min_w_0()
            .truncate()
            .text_size(px(text::SM))
            .line_height(px(text::SM_LINE))
            .font_weight(FontWeight::MEDIUM)
            .child(label),
    );
    // A lock for private avatars, as the worlds tab marks private worlds.
    if s(Some(row), "releaseStatus") == "private" {
        name_row = name_row.child(div().flex_none().child(hint_tooltip(
            ("avatar-private", index),
            icon("lock", 14., p.get("muted-foreground")),
            t("dialog.avatar.tags.private", cx),
        )));
    }
    let mut text_col = div().flex_1().min_w_0().overflow_hidden().child(name_row);
    if let Some(subtitle) = subtitle {
        text_col = text_col.child(
            div()
                .truncate()
                .text_size(px(text::XS))
                .line_height(px(16.))
                .text_color(p.get("content-tertiary"))
                .child(subtitle),
        );
    }
    div()
        .id(("avatar-row", index))
        .flex()
        .items_center()
        .w_full()
        .min_w_0()
        .gap(px(10.))
        .px(px(8.))
        .py(px(6.))
        .rounded(radius_lg())
        .text_color(p.get("foreground"))
        .cursor_pointer()
        .hover(move |s| s.bg(p.get("state-hover-surface")))
        .on_click(move |_, window, cx| {
            let id = row_id(&target);
            if id.is_empty() {
                return;
            }
            open_avatar(
                AvatarTarget {
                    avatar_id: id,
                    title: s(Some(&target), "name").to_string(),
                    seed: Some(target.clone()),
                },
                window,
                cx,
            );
        })
        .child(EntityAvatar::new(EntityKind::Avatar, image))
        .child(text_col)
        .into_any_element()
}

/// What the shown avatars are built from: revision, query, sort and release.
type ViewKey = (u64, String, &'static str, &'static str);

/// The Avatars tab's state (`useUserDialogTabData`'s `avatars`).
pub(super) struct AvatarsTab {
    session: Entity<Session>,
    user_id: String,
    is_me: bool,
    search: Entity<InputState>,
    query: String,
    sort: usize,
    /// The index into [`RELEASE_STATUSES`].
    release: usize,
    status: Status,
    rows: Vec<Value>,
    /// `profile.avatars`: shown until the first load lands.
    fallback: Vec<Value>,
    loaded: bool,
    /// Bumped by each change of `rows` or `fallback`.
    revision: u64,
    /// The rows that match, sorted.
    shown: Option<(ViewKey, Rc<Vec<Value>>)>,
    /// `useHasLicensedAvatars`.
    has_licensed: bool,
    licensed: Option<Vec<Value>>,
    generation: u64,
    /// Your avatars changed elsewhere, or the search providers for
    /// someone else's.
    seen: Seen,
    _subs: Vec<Subscription>,
}

impl AvatarsTab {
    fn new(
        session: Entity<Session>,
        user_id: String,
        is_me: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t("dialog.user.action.search_avatars", cx).to_string();
        let (search, sub) = search_input(&placeholder, window, cx, |this: &mut Self, q| {
            this.query = q;
        });
        let mut this = Self {
            session,
            user_id,
            is_me,
            search,
            query: String::new(),
            sort: 0,
            release: 0,
            status: Status::Idle,
            rows: Vec::new(),
            fallback: Vec::new(),
            loaded: false,
            revision: 0,
            shown: None,
            has_licensed: false,
            licensed: None,
            generation: 0,
            seen: Seen::new(if is_me {
                Topic::Avatars
            } else {
                Topic::AvatarProviders
            }),
            _subs: vec![sub],
        };
        if is_me {
            this.read_sort(cx);
            this.fetch_licensed_flag(cx);
        }
        this.load(false, cx);
        this
    }

    /// The stored `UserDialogAvatarSort`.
    fn read_sort(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let stored = backend
                .call(|h| h.config_string(SORT_CONFIG_KEY, "name"))
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |tab, cx| {
                tab.sort = sort_index(&stored);
                cx.notify();
            });
        })
        .detach();
    }

    /// `useHasLicensedAvatars`: whether the Licensed filter is offered.
    fn fetch_licensed_flag(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move { fetch_licensed(h).await })
                .await;
            let _ = this.update(cx, |tab, cx| {
                match result {
                    Some(Ok(rows)) => {
                        tab.has_licensed = !rows.is_empty();
                        tab.licensed = Some(rows);
                    }
                    _ => tab.has_licensed = false,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn licensed_selected(&self) -> bool {
        self.is_me && RELEASE_STATUSES[self.release].1 == "licensed"
    }

    /// `loadTab('avatars', { force: true })`; `refetch` skips the licensed
    /// cache.
    fn load(&mut self, refetch: bool, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let (backend, current_user) = {
            let session = self.session.read(cx);
            (session.backend.clone(), session.current_user.clone())
        };
        let Some(backend) = backend else {
            self.status = Status::Error("not signed in".into());
            return;
        };
        self.status = Status::Running;
        cx.notify();
        let user_id = self.user_id.clone();
        let (is_me, licensed) = (self.is_me, self.licensed_selected());
        let cached = self.licensed.clone().filter(|_| licensed && !refetch);
        let current_avatar = s(Some(&current_user), "currentAvatar").to_string();
        let swap_time = current_user
            .get("$previousAvatarSwapTime")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .unwrap_or(0.);
        cx.spawn(async move |this, cx| {
            let result: Result<Vec<Value>, String> = match (is_me, licensed, cached) {
                (true, true, Some(rows)) => Ok(rows),
                (true, true, None) => backend
                    .call_async(move |h| async move { fetch_licensed(h).await })
                    .await
                    .unwrap_or_else(|| Err("runtime stopped".into())),
                (true, false, _) => backend
                    .call_async(
                        move |h| async move { fetch_own(h, current_avatar, swap_time).await },
                    )
                    .await
                    .unwrap_or_else(|| Err("runtime stopped".into())),
                (false, _, _) => backend
                    .call_async(move |h| async move { fetch_provider(h, user_id).await })
                    .await
                    .unwrap_or_else(|| Err("runtime stopped".into())),
            };
            let _ = this.update(cx, |tab, cx| {
                if tab.generation != generation {
                    return;
                }
                match result {
                    Ok(rows) => {
                        if licensed {
                            tab.has_licensed = !rows.is_empty();
                            tab.licensed = Some(rows.clone());
                        }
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

    /// `changeAvatarSort`: kept in the config and applied to the rows.
    fn change_sort(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.sort == index {
            return;
        }
        self.sort = index;
        if self.is_me {
            let value = AVATAR_SORTS[index].1.to_string();
            self.session.update(cx, |s, cx| {
                s.set_config(vec![(SORT_CONFIG_KEY, value)], cx);
            });
        }
        cx.notify();
    }

    /// `changeAvatarReleaseStatus`: the own avatars reload only when the
    /// Licensed source starts or stops (the other filters apply to the rows
    /// already loaded).
    fn change_release(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.release == index {
            return;
        }
        let was_licensed = self.licensed_selected();
        self.release = index;
        if self.is_me && was_licensed != self.licensed_selected() {
            self.load(false, cx);
        }
        cx.notify();
    }
}

impl Render for AvatarsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.seen.changed() {
            self.load(true, cx);
        }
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
        let release = if self.is_me {
            RELEASE_STATUSES[self.release].1
        } else {
            "all"
        };
        let sort = if self.is_me {
            AVATAR_SORTS[self.sort].1
        } else {
            "name"
        };
        let total = rows.len();
        let mut slot = self.shown.take();
        let key = (self.revision, self.query.clone(), sort, release);
        let visible = cached(&mut slot, key, |(_, query, sort, release)| {
            let mut visible = filter_rows(rows, query);
            if *release != "all" && *release != "licensed" {
                visible.retain(|avatar| s(Some(avatar), "releaseStatus") == *release);
            }
            sort_avatar_rows(&mut visible, sort);
            visible
        });
        self.shown = slot;
        let endpoint = self.session.read(cx).endpoint.clone();

        let mut views: Vec<AnyElement> = Vec::new();
        if self.is_me {
            let labels: Vec<SharedString> = AVATAR_SORTS.iter().map(|(k, _)| t(k, cx)).collect();
            views.push(sort_select(
                "user-avatars-sort",
                labels,
                self.sort,
                running,
                {
                    let this = this.clone();
                    move |i, _, cx| this.update(cx, |tab, cx| tab.change_sort(i, cx))
                },
            ));
            // `releaseStatusOptions`: Licensed only when there are licensed
            // avatars (or it is the picked one).
            let shown: Vec<usize> = (0..RELEASE_STATUSES.len())
                .filter(|i| {
                    RELEASE_STATUSES[*i].1 != "licensed" || self.has_licensed || self.release == *i
                })
                .collect();
            let options: Vec<SegmentOption> = shown
                .iter()
                .map(|i| SegmentOption::new(t(RELEASE_STATUSES[*i].0, cx)))
                .collect();
            let selected = shown.iter().position(|i| *i == self.release);
            views.push(
                toolbar_segmented("user-avatars-release", &options, selected, false, {
                    let this = this.clone();
                    move |i, _, cx| {
                        if let Some(index) = shown.get(i).copied() {
                            this.update(cx, |tab, cx| tab.change_release(index, cx));
                        }
                    }
                })
                .into_any_element(),
            );
        }
        let header = search_header(
            "user-avatars",
            views,
            total,
            visible.len(),
            &self.query,
            &self.search,
            running,
            move |_, cx| this.update(cx, |tab, cx| tab.load(true, cx)),
            Vec::new(),
            cx,
        );
        let list = if !error.is_empty() || visible.is_empty() {
            let title = t("dialog.user.empty.no_avatars", cx);
            entity_list_state(
                "user-avatars-list",
                &title,
                error.is_empty() && running,
                &error,
                cx,
            )
        } else {
            let rows = visible.clone();
            windowed_grid(
                child_id("user-avatars-list", "grid"),
                rows.len(),
                Rc::default(),
                move |i, _, cx| avatar_row(i, &rows[i], &endpoint, cx),
                window,
                cx,
            )
        };
        entity_dialog_tab_content("user-dialog-avatars", window, cx)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(header)
            .child(list)
    }
}

/// `UserDialogAvatarsTab` for the dialog's user.
pub(super) fn avatars_tab(
    d: &mut UserDialog,
    window: &mut Window,
    cx: &mut Context<UserDialog>,
) -> AnyElement {
    let tab = match d.tab_views.avatars.clone() {
        Some(tab) => tab,
        None => {
            let (session, user_id, is_me) =
                (d.session.clone(), d.user_id.clone(), d.is_current_user(cx));
            let tab = cx.new(|cx| AvatarsTab::new(session, user_id, is_me, window, cx));
            d.tab_views.avatars = Some(tab.clone());
            tab
        }
    };
    // `profile.avatars` stands in until the first load lands.
    if !tab.read(cx).loaded {
        let fallback = d
            .profile
            .as_ref()
            .map(|p| first_array(p, &["avatars", "$avatars"]))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn names(rows: &[Value]) -> Vec<&str> {
        rows.iter().map(|r| s(Some(r), "name")).collect()
    }

    #[test]
    fn sorts_by_name_then_newest_update_or_upload() {
        let mut rows = vec![
            json!({ "name": "b", "updated_at": "2024-01-01", "created_at": "2023-01-01" }),
            json!({ "name": "A", "updated_at": "2025-01-01", "created_at": "2022-01-01" }),
            json!({ "name": "c", "updatedAt": "2023-06-01", "createdAt": "2024-06-01" }),
        ];
        sort_avatar_rows(&mut rows, "name");
        assert_eq!(names(&rows), ["A", "b", "c"]);
        sort_avatar_rows(&mut rows, "update");
        assert_eq!(names(&rows), ["A", "b", "c"]);
        sort_avatar_rows(&mut rows, "createdAt");
        assert_eq!(names(&rows), ["c", "b", "A"]);
    }

    #[test]
    fn unknown_sort_falls_back_to_name() {
        assert_eq!(sort_index("update"), 1);
        assert_eq!(sort_index(" createdAt "), 2);
        assert_eq!(sort_index("bogus"), 0);
    }

    #[test]
    fn provider_selection_follows_the_config() {
        let list = json!([DEFAULT_PROVIDER, "https://x.example/s"]).to_string();
        assert_eq!(
            selected_provider(true, &list, "https://x.example/s").as_deref(),
            Some("https://x.example/s")
        );
        assert_eq!(
            selected_provider(true, &list, "").as_deref(),
            Some(DEFAULT_PROVIDER)
        );
        assert_eq!(selected_provider(false, &list, ""), None);
        assert_eq!(selected_provider(true, "[]", ""), None);
        let old = json!(["https://api.avtrdb.com/v1/avatar/search/vrcx"]).to_string();
        assert_eq!(
            selected_provider(true, &old, "").as_deref(),
            Some(DEFAULT_PROVIDER)
        );
    }
}
