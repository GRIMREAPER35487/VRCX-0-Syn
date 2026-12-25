//! The `tool-group-moderation` page (`GroupModerationPage.tsx`): a rail of
//! the groups the user can moderate and the moderation workspace of the
//! selected one.
//!
//! `useModeratableGroups` is [`GroupModerationPage::load_list`], the
//! workspace (`GroupModerationWorkspace`) is in [`workspace`], its bulk
//! actions in [`bulk`], the audit logs in [`logs`], the ban import in
//! [`ban_import`]; [`rows`] and [`perms`] are the pure rules.
//!
//! The rail's pending join request counts are [`join_counts`].
//!
//! The batch progress is read from `Session::ancillary` under
//! [`bulk::PROGRESS_EVENT`].

pub(crate) mod ban_import;
mod bulk;
mod fetch;
mod files;
pub(crate) mod join_counts;
mod logs;
mod perms;
mod rows;
mod table;
mod ui;
mod workspace;

use std::time::Duration;

use gpui::{
    canvas, div, prelude::*, AnyElement, Context, CursorStyle, Entity, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_application::social::VrchatGroupIdInput;
use vrcx_0_native_kit::components::{spinner_sized, Badge, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::{user_facing_error, EmptyVariant};
use vrcx_0_native_kit::page::{
    empty_state, loading_state, page_back_button, page_body, page_scaffold, page_title,
    page_toolbar, page_toolbar_row, ToolbarSearch,
};
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{text, text_features, theme};

use self::fetch::{fetch_overview, fetch_profile, OverviewGroup};
use self::perms::{has_any_moderation_permission, has_group_moderation_permission};
use self::ui::group_icon;
use self::workspace::{Status, Workspace};
use crate::confusables::to_search_key;
use crate::entity::actions;
use crate::entity::user::image_url;
use crate::revisions::{Seen, Topic, Visit};
use crate::session::Session;

/// `RAIL_DEFAULT_SIZE_PX`, `RAIL_MIN_SIZE_PX`, `RAIL_MAX_SIZE_PX` and
/// `MAIN_MIN_SIZE_PX`.
const RAIL_DEFAULT_WIDTH: f32 = 240.;
const RAIL_MIN_WIDTH: f32 = 200.;
const RAIL_MAX_WIDTH: f32 = 420.;
const MAIN_MIN_WIDTH: f32 = 320.;

pub struct GroupModerationPage {
    session: Entity<Session>,
    /// The group of the route (`useParams`).
    group_id: String,
    groups: Vec<OverviewGroup>,
    list_status: Status,
    list_error: String,
    permissions_degraded: bool,
    list_seq: u64,
    profile: Option<Value>,
    profile_status: Status,
    profile_error: String,
    profile_seq: u64,
    workspace: Option<Entity<Workspace>>,
    /// Groups, roles or memberships changed on another screen.
    groups_seen: Seen,
    /// New moderator roles and join requests arrive from VRChat.
    visit: Visit,
    /// What the data was requested for (user, endpoint).
    loaded_for: (String, String),
    /// The rail's search field.
    search: Entity<InputState>,
    query: String,
    /// The rail's width, kept in pixels (`preserve-pixel-size`).
    rail_width: f32,
    /// A splitter drag: the pointer and the width when it began.
    rail_drag: Option<(f32, f32)>,
    /// The width of the rail and the workspace together, from the last
    /// layout.
    body_width: std::rc::Rc<std::cell::Cell<f32>>,
    _subs: Vec<Subscription>,
}

impl GroupModerationPage {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = vrcx_0_native_kit::input::localized_input_state(
            "dialog.user.action.search_groups",
            window,
            cx,
        );
        let subs = vec![
            cx.observe(&session, |page, _, cx| page.on_session(cx)),
            cx.subscribe_in(&search, window, |page, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    page.query = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        ];
        let mut page = Self {
            session,
            group_id: String::new(),
            groups: Vec::new(),
            list_status: Status::Idle,
            list_error: String::new(),
            permissions_degraded: false,
            list_seq: 0,
            profile: None,
            profile_status: Status::Idle,
            profile_error: String::new(),
            profile_seq: 0,
            workspace: None,
            groups_seen: Seen::new(Topic::Groups),
            visit: Visit::preloaded(Duration::from_secs(60)),
            loaded_for: (String::new(), String::new()),
            search,
            query: String::new(),
            rail_width: RAIL_DEFAULT_WIDTH,
            rail_drag: None,
            body_width: Default::default(),
            _subs: subs,
        };
        page.on_session(cx);
        page
    }

    /// The deep link: `/tools/group-moderation/:groupId`.
    pub fn show(&mut self, group_id: Option<String>, cx: &mut Context<Self>) {
        let next = group_id.unwrap_or_default();
        if next == self.group_id {
            return;
        }
        self.group_id = next;
        self.load_profile(cx);
        cx.notify();
    }

    fn identity(&self, cx: &gpui::App) -> (String, String) {
        let s = self.session.read(cx);
        if s.ready() {
            (s.user_id.to_string(), s.endpoint.clone())
        } else {
            (String::new(), String::new())
        }
    }

    fn on_session(&mut self, cx: &mut Context<Self>) {
        let identity = self.identity(cx);
        if identity != self.loaded_for {
            self.loaded_for = identity;
            // The other account's groups go before the new ones arrive.
            self.groups.clear();
            self.list_status = Status::Idle;
            self.visit.mark();
            self.load_list(cx);
            self.load_profile(cx);
        }
    }

    /// `useModeratableGroups`: the groups the user holds a moderation
    /// permission in.
    fn load_list(&mut self, cx: &mut Context<Self>) {
        let (user, endpoint) = self.loaded_for.clone();
        self.list_seq += 1;
        let seq = self.list_seq;
        if user.is_empty() {
            self.groups.clear();
            self.list_status = Status::Idle;
            self.list_error.clear();
            cx.notify();
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        // A loaded rail stays while it is read again.
        let quiet = self.list_status == Status::Ready;
        if !quiet {
            self.list_status = Status::Running;
            self.list_error.clear();
            cx.notify();
        }
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move { fetch_overview(h, user, endpoint).await })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |page, cx| {
                if page.list_seq != seq {
                    return;
                }
                match result {
                    Ok((groups, degraded)) => {
                        page.groups = groups
                            .into_iter()
                            .filter(|g| has_any_moderation_permission(&g.permissions))
                            .collect();
                        page.permissions_degraded = degraded;
                        page.list_status = Status::Ready;
                    }
                    // A reload that fails keeps the rail.
                    Err(_) if quiet => {}
                    Err(message) => {
                        page.groups.clear();
                        let fallback = t(
                            "host.tools_dialogs.toast.failed_to_load_moderatable_groups",
                            cx,
                        );
                        page.list_error = user_facing_error(&message, &fallback);
                        page.list_status = Status::Error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The profile effect keyed by the group and the endpoint.
    fn load_profile(&mut self, cx: &mut Context<Self>) {
        self.profile_seq += 1;
        let seq = self.profile_seq;
        self.workspace = None;
        self.profile_error.clear();
        if self.group_id.is_empty() {
            self.profile = None;
            self.profile_status = Status::Idle;
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.profile_status = Status::Running;
        let group_id = self.group_id.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move { fetch_profile(h, group_id).await })
                .await
                .unwrap_or_else(|| Err("The runtime stopped.".to_string()));
            let _ = this.update(cx, |page, cx| {
                if page.profile_seq != seq {
                    return;
                }
                match result {
                    Ok(profile) => {
                        page.profile = Some(profile);
                        page.profile_status = Status::Ready;
                    }
                    Err(message) => {
                        let fallback = t(
                            "host.tools_dialogs.toast.failed_to_open_group_moderation",
                            cx,
                        );
                        page.profile_error = user_facing_error(&message, &fallback);
                        page.profile_status = Status::Error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Reads the open group's profile again, keeping the workspace with its
    /// selection, searches and running batch.
    fn refresh_profile(&mut self, cx: &mut Context<Self>) {
        if self.profile_status == Status::Error {
            self.load_profile(cx);
            return;
        }
        if self.profile_status != Status::Ready {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.profile_seq += 1;
        let seq = self.profile_seq;
        let group_id = self.group_id.clone();
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move { fetch_profile(h, group_id).await })
                .await;
            let _ = this.update(cx, |page, cx| {
                let Some(Ok(profile)) = result else { return };
                if page.profile_seq != seq || page.profile.as_ref() == Some(&profile) {
                    return;
                }
                if let Some(workspace) = &page.workspace {
                    workspace.update(cx, |w, cx| w.set_group(profile.clone(), cx));
                }
                page.profile = Some(profile);
                cx.notify();
            });
        })
        .detach();
    }

    fn select_group(&mut self, group_id: &str, cx: &mut Context<Self>) {
        self.show(Some(group_id.to_string()), cx);
    }

    /// `useGroupJoinRequestCounts`' queries: looks up each countable
    /// group's count that needs it; `mounted` when the page has just been
    /// opened.
    fn sync_join_counts(&mut self, mounted: bool, cx: &mut Context<Self>) {
        let (user, endpoint) = self.loaded_for.clone();
        if user.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        for group in &self.groups {
            if !join_counts::can_count(&group.permissions) {
                continue;
            }
            let key = (user.clone(), endpoint.clone(), group.group_id.clone());
            if !join_counts::begin(&key, mounted, cx) {
                continue;
            }
            let backend = backend.clone();
            let group_id = group.group_id.clone();
            cx.spawn(async move |this, cx| {
                let result = backend
                    .call_async(move |h| async move {
                        h.groups()
                            .join_request_count(VrchatGroupIdInput { group_id })
                            .await
                            .map_err(|e| e.to_string())
                    })
                    .await
                    .and_then(Result::ok);
                let _ = this.update(cx, |_, cx| {
                    join_counts::finish(&key, result, cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn join_count(&self, group: &OverviewGroup, cx: &gpui::App) -> Option<join_counts::Entry> {
        join_counts::can_count(&group.permissions).then(|| {
            let (user, endpoint) = self.loaded_for.clone();
            join_counts::get(&(user, endpoint, group.group_id.clone()), cx)
        })
    }

    /// `GroupJoinRequestBadge`.
    fn join_badge(group_id: &str, entry: join_counts::Entry, cx: &gpui::App) -> Option<AnyElement> {
        match entry.count {
            None => entry.loading.then(|| {
                spinner_sized(
                    SharedString::from(format!("gm-rail-count-{group_id}")),
                    14.,
                    theme(cx).palette().get("muted-foreground"),
                )
                .into_any_element()
            }),
            Some(0) => None,
            Some(count) => Some(
                div()
                    .flex_none()
                    .font_features(text_features(&["tnum"]))
                    .child(Badge::new(join_counts::format_count(count)))
                    .into_any_element(),
            ),
        }
    }

    /// The rail's width, within its limits and leaving the workspace its
    /// minimum.
    fn clamped_rail_width(width: f32, body_width: f32) -> f32 {
        let mut max = RAIL_MAX_WIDTH;
        if body_width > 0. {
            max = max.min(body_width - MAIN_MIN_WIDTH);
        }
        width.min(max).max(RAIL_MIN_WIDTH)
    }

    /// `ResizableHandle withHandle`: a 1px divider with a grip, dragged to
    /// resize the rail.
    fn splitter(&self, cx: &mut Context<Self>) -> AnyElement {
        let border = theme(cx).palette().get("border");
        let body = self.body_width.clone();
        let dragging = self.rail_drag.is_some();
        let page = cx.entity().downgrade();
        let drag = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                if !dragging {
                    return;
                }
                let moved = page.clone();
                let body = body.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, _, _, cx| {
                    let _ = moved.update(cx, |page, cx| {
                        // Released outside the window: no mouse up arrives.
                        if ev.pressed_button != Some(MouseButton::Left) {
                            if page.rail_drag.take().is_some() {
                                cx.notify();
                            }
                        } else if let Some((start, width)) = page.rail_drag {
                            let next = width + css(ev.position.x) - start;
                            page.rail_width = Self::clamped_rail_width(next, body.get());
                            cx.notify();
                        }
                    });
                });
                let released = page.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    let _ = released.update(cx, |page, cx| {
                        page.rail_drag = None;
                        cx.notify();
                    });
                });
            },
        )
        .absolute()
        .size_full();
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h_full()
            .w(px(1.))
            .bg(border)
            .child(
                div()
                    .absolute()
                    .flex_none()
                    .w(px(4.))
                    .h(px(24.))
                    .rounded(px(8.))
                    .bg(border),
            )
            .child(
                div()
                    .id("gm-rail-splitter")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(-5.))
                    .w(px(11.))
                    .cursor(CursorStyle::ResizeColumn)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|page, e: &MouseDownEvent, _, cx| {
                            page.rail_drag = Some((
                                css(e.position.x),
                                Self::clamped_rail_width(page.rail_width, page.body_width.get()),
                            ));
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            )
            .child(drag)
            .into_any_element()
    }

    // ------------------------------------------------------------ Drawing

    fn retry_button(
        id: &'static str,
        on_click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Button {
        let page = cx.weak_entity();
        Button::new(id, t("common.action.retry", cx))
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .on_click(move |_, _, cx| {
                let _ = page.update(cx, |page, cx| on_click(page, cx));
            })
    }

    fn rail(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let mut rail = div()
            .flex()
            .flex_col()
            .flex_none()
            .h_full()
            .min_w_0()
            .w(px(Self::clamped_rail_width(
                self.rail_width,
                self.body_width.get(),
            )))
            .bg(p.get("muted").opacity(0.3));
        let counts: Vec<join_counts::Entry> = self
            .groups
            .iter()
            .filter_map(|group| self.join_count(group, cx))
            .collect();
        let refresh = (!counts.is_empty()).then(|| {
            let loading = counts.iter().any(|entry| entry.loading);
            let (user, endpoint) = self.loaded_for.clone();
            Button::new("gm-rail-refresh-counts", "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("refresh-cw")
                .loading(loading)
                .title(t(
                    "host.tools_dialogs.group_moderation.refresh_join_request_counts",
                    cx,
                ))
                .on_click(move |_, _, cx| join_counts::invalidate_scope(&user, &endpoint, cx))
        });
        rail = rail.child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .py(px(6.))
                .pl(px(12.))
                .pr(px(6.))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(text::XS))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(muted)
                        .child(
                            t("host.tools_dialogs.group_moderation.rail_title", cx).to_uppercase(),
                        ),
                )
                .children(refresh),
        );
        if !self.groups.is_empty() {
            let width = Self::clamped_rail_width(self.rail_width, self.body_width.get());
            rail =
                rail.child(
                    div().flex_none().px(px(6.)).pb(px(6.)).child(
                        ToolbarSearch::new("gm-rail-search", &self.search).width(width - 12.),
                    ),
                );
        }
        if self.permissions_degraded {
            rail = rail.child(
                div()
                    .px(px(12.))
                    .pb(px(8.))
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(t(
                        "host.tools_dialogs.group_moderation.permissions_degraded",
                        cx,
                    )),
            );
        }
        let body: AnyElement = match self.list_status {
            Status::Running => loading_state(
                "gm-rail-loading",
                t("host.tools_dialogs.group_moderation.loading", cx),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element(),
            Status::Error => empty_state(
                String::new(),
                Some(&self.list_error),
                EmptyVariant::Panel,
                cx,
            )
            .child(Self::retry_button(
                "gm-rail-retry",
                |page, cx| page.load_list(cx),
                cx,
            ))
            .into_any_element(),
            _ if self.groups.is_empty() => empty_state(
                t("host.tools_dialogs.group_moderation.empty_title", cx).to_string(),
                Some(&t(
                    "host.tools_dialogs.group_moderation.empty_description",
                    cx,
                )),
                EmptyVariant::Panel,
                cx,
            )
            .into_any_element(),
            _ => {
                let mut list = div()
                    .id("gm-rail-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .smooth_scroll_y(window, cx)
                    .gap(px(4.))
                    .p(px(6.));
                let visible = filter_moderation_groups(&self.groups, &self.query);
                if visible.is_empty() {
                    list = list.child(
                        div()
                            .px(px(6.))
                            .py(px(8.))
                            .text_size(px(text::XS))
                            .text_color(muted)
                            .child(t("view.my_groups.empty_search", cx)),
                    );
                }
                for group in visible {
                    let active = group.group_id == self.group_id;
                    let page = cx.weak_entity();
                    let id = group.group_id.clone();
                    let icon = if group.icon_url.is_empty() {
                        String::new()
                    } else {
                        image_url(&group.icon_url, 64, &self.loaded_for.1)
                    };
                    let mut text_col = div().flex().flex_col().flex_1().min_w_0().child(
                        div()
                            .truncate()
                            .text_size(px(text::SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(SharedString::from(if group.name.is_empty() {
                                group.group_id.clone()
                            } else {
                                group.name.clone()
                            })),
                    );
                    if let Some(count) = group.member_count {
                        text_col = text_col.child(
                            div()
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .font_features(text_features(&["tnum"]))
                                .child(t_with(
                                    "host.tools_dialogs.group_moderation.member_count",
                                    &[("count", count.to_string())],
                                    cx,
                                )),
                        );
                    }
                    list = list.child(
                        div()
                            .id(SharedString::from(format!("gm-rail-{}", group.group_id)))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .when(active, |el| el.bg(p.get("accent")))
                            .hover(|el| el.bg(p.get("accent")))
                            .on_click(move |_, _, cx| {
                                let id = id.clone();
                                let _ = page.update(cx, |page, cx| page.select_group(&id, cx));
                            })
                            .child(group_icon(&icon, 40., "shield-user", cx))
                            .child(text_col)
                            .children(
                                self.join_count(group, cx)
                                    .and_then(|e| Self::join_badge(&group.group_id, e, cx)),
                            ),
                    );
                }
                list.into_any_element()
            }
        };
        rail.child(div().flex().flex_col().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    fn main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let area = div().flex().flex_col().flex_1().min_w_0().min_h_0();
        if self.group_id.is_empty() {
            return area
                .child(empty_state(
                    t(
                        "host.tools_dialogs.group_moderation.select_a_group_title",
                        cx,
                    )
                    .to_string(),
                    Some(&t(
                        "host.tools_dialogs.group_moderation.select_a_group_description",
                        cx,
                    )),
                    EmptyVariant::Page,
                    cx,
                ))
                .into_any_element();
        }
        if self.profile_status == Status::Running {
            return area
                .child(loading_state(
                    "gm-main-loading",
                    t("host.tools_dialogs.group_moderation.loading", cx),
                    EmptyVariant::Page,
                    cx,
                ))
                .into_any_element();
        }
        let Some(profile) = self
            .profile
            .clone()
            .filter(|_| self.profile_status == Status::Ready)
        else {
            let message = if self.profile_error.is_empty() {
                t(
                    "host.tools_dialogs.toast.failed_to_open_group_moderation",
                    cx,
                )
                .to_string()
            } else {
                self.profile_error.clone()
            };
            return area
                .child(
                    empty_state(String::new(), Some(&message), EmptyVariant::Page, cx).child(
                        Self::retry_button("gm-main-retry", |page, cx| page.load_profile(cx), cx),
                    ),
                )
                .into_any_element();
        };

        let p = theme(cx).palette().clone();
        let text_of = |key: &str| {
            profile
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let name = {
            let name = text_of("name");
            if name.is_empty() {
                text_of("id")
            } else {
                name
            }
        };
        let icon = {
            let url = text_of("iconUrl");
            if url.is_empty() {
                url
            } else {
                image_url(&url, 128, &self.loaded_for.1)
            }
        };
        let count = |key: &str| {
            profile
                .get(key)
                .and_then(Value::as_i64)
                .map(|n| n.to_string())
                .unwrap_or_default()
        };
        let mut title = div().flex().flex_col().min_w_0().child(
            div()
                .truncate()
                .text_size(px(text::BASE))
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(SharedString::from(name)),
        );
        if has_group_moderation_permission(&profile) {
            title = title.child(
                div()
                    .truncate()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .font_features(text_features(&["tnum"]))
                    .child(t_with(
                        "host.tools_dialogs.group_moderation.member_online_count",
                        &[
                            ("members", count("memberCount")),
                            ("online", count("onlineMemberCount")),
                        ],
                        cx,
                    )),
            );
        }

        // The workspace is kept for as long as the profile is.
        if self.workspace.is_none() {
            let session = self.session.clone();
            let endpoint = self.loaded_for.1.clone();
            self.workspace =
                Some(cx.new(|cx| Workspace::new(session, profile.clone(), endpoint, window, cx)));
        }
        let workspace: AnyElement = self
            .workspace
            .clone()
            .map(IntoElement::into_any_element)
            .unwrap_or_else(|| div().into_any_element());
        area.overflow_hidden()
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(12.))
                    .mb(px(12.))
                    .child(group_icon(&icon, 40., "shield-user", cx))
                    .child(title),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(workspace),
            )
            .into_any_element()
    }
}

impl Render for GroupModerationPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Element state lives while the page is drawn frame after frame, so
        // it is made anew each time the page is opened.
        let mut mounted = false;
        window.use_keyed_state("group-moderation-mounted", cx, |_, _| {
            mounted = true;
        });
        let changed = self.groups_seen.changed();
        let reopened = self.visit.reopened();
        if changed || reopened {
            self.load_list(cx);
            self.refresh_profile(cx);
        }
        // The rows also change in VRChat; the workspace watches the rest.
        if reopened {
            if let Some(workspace) = &self.workspace {
                workspace.update(cx, |w, cx| w.reload_quietly(cx));
            }
        }
        self.sync_join_counts(mounted, cx);
        // `/tools/group-moderation/:groupId` (`navigate_with`), read once.
        if let Some(params) = crate::route_params::take("tool-group-moderation", cx) {
            if let Some(id) = route_group_id(&params) {
                self.show(Some(id), cx);
            }
        }
        let back = page_back_button(
            "group-moderation-back",
            t("nav_tooltip.tools", cx),
            |_, window, cx| actions::navigate("tools".to_string(), window, cx),
            cx,
        );
        let header = page_toolbar().child(
            page_toolbar_row()
                .items_center()
                .child(back)
                .child(page_title(t("view.tools.group.moderation", cx), cx)),
        );
        let rail = self.rail(window, cx);
        let splitter = self.splitter(cx);
        let main = self.main(window, cx);
        let body_width = self.body_width.clone();
        let measure = canvas(
            move |bounds, window, _| {
                let width = css(bounds.size.width);
                if body_width.get() != width {
                    body_width.set(width);
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        page_scaffold(true).child(header).child(
            page_body().child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .when(self.rail_drag.is_some(), |el| {
                        el.cursor(CursorStyle::ResizeColumn)
                    })
                    .child(measure)
                    .child(rail)
                    .child(splitter)
                    .child(main),
            ),
        )
    }
}

/// `filterModerationGroups`: by name (else id), fancy-font letters matching
/// plain ones (`toSearchKey`).
fn filter_moderation_groups<'a>(
    groups: &'a [OverviewGroup],
    search: &str,
) -> Vec<&'a OverviewGroup> {
    let query = to_search_key(search.trim());
    groups
        .iter()
        .filter(|group| {
            query.is_empty()
                || to_search_key(if group.name.is_empty() {
                    &group.group_id
                } else {
                    &group.name
                })
                .contains(&query)
        })
        .collect()
}

/// The `groupId` route param, when it names a group.
fn route_group_id(params: &std::collections::HashMap<String, String>) -> Option<String> {
    params
        .get("groupId")
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
}

#[cfg(test)]
mod route_param_tests {
    use super::*;

    #[test]
    fn the_rail_filters_by_name_or_id() {
        let group = |id: &str, name: &str| OverviewGroup {
            group_id: id.to_string(),
            name: name.to_string(),
            icon_url: String::new(),
            member_count: None,
            permissions: Vec::new(),
        };
        let groups = [group("grp_1", "Night Owls"), group("grp_2", "")];
        let ids = |search: &str| -> Vec<&str> {
            filter_moderation_groups(&groups, search)
                .iter()
                .map(|g| g.group_id.as_str())
                .collect()
        };
        assert_eq!(ids("  "), ["grp_1", "grp_2"]);
        assert_eq!(ids("owl"), ["grp_1"]);
        assert_eq!(ids("GRP_2"), ["grp_2"]);
        assert!(ids("zzz").is_empty());
    }

    #[test]
    fn the_rail_width_stays_within_its_limits() {
        let clamp = GroupModerationPage::clamped_rail_width;
        assert_eq!(clamp(100., 1000.), 200.);
        assert_eq!(clamp(600., 1000.), 420.);
        assert_eq!(clamp(400., 600.), 280.);
        assert_eq!(clamp(240., 0.), 240.);
    }

    #[test]
    fn group_id_param() {
        let mut params = std::collections::HashMap::new();
        assert_eq!(route_group_id(&params), None);
        params.insert("groupId".to_string(), " ".to_string());
        assert_eq!(route_group_id(&params), None);
        params.insert("groupId".to_string(), "grp_1".to_string());
        assert_eq!(route_group_id(&params).as_deref(), Some("grp_1"));
    }
}
