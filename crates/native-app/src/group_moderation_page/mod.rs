//! The `tool-group-moderation` page (`GroupModerationPage.tsx`): a rail of
//! the groups the user can moderate and the moderation workspace of the
//! selected one.
//!
//! `useModeratableGroups` is [`GroupModerationPage::load_list`], the
//! workspace (`GroupModerationWorkspace`) is in [`workspace`], its bulk
//! actions in [`bulk`], the audit logs in [`logs`], the ban import in
//! [`ban_import`]; [`rows`] and [`perms`] are the pure rules.
//!
//! The batch progress is read from `Session::ancillary` under
//! [`bulk::PROGRESS_EVENT`].

pub(crate) mod ban_import;
mod bulk;
mod fetch;
mod files;
mod logs;
mod perms;
mod rows;
mod table;
mod ui;
mod workspace;

use gpui::{div, prelude::*, AnyElement, Context, Entity, SharedString, Subscription, Window};
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::{user_facing_error, EmptyVariant};
use vrcx_0_native_kit::page::{
    empty_state, loading_state, page_back_button, page_body, page_scaffold, page_title,
    page_toolbar, page_toolbar_row,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{text, text_features, theme};

use self::fetch::{fetch_overview, fetch_profile, OverviewGroup};
use self::perms::{has_any_moderation_permission, has_group_moderation_permission};
use self::ui::group_icon;
use self::workspace::{Status, Workspace};
use crate::entity::actions;
use crate::entity::user::image_url;
use crate::session::Session;

const RAIL_WIDTH: f32 = 240.;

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
    /// What the data was requested for (user, endpoint).
    loaded_for: (String, String),
    _subs: Vec<Subscription>,
}

impl GroupModerationPage {
    pub fn new(session: Entity<Session>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subs = vec![cx.observe(&session, |page, _, cx| page.on_session(cx))];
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
            loaded_for: (String::new(), String::new()),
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
        self.list_status = Status::Running;
        self.list_error.clear();
        cx.notify();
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

    fn select_group(&mut self, group_id: &str, cx: &mut Context<Self>) {
        self.show(Some(group_id.to_string()), cx);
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
            .w(px(RAIL_WIDTH))
            .border_r_1()
            .border_color(p.get("border"))
            .bg(p.get("muted").opacity(0.3))
            .child(
                div()
                    .flex_none()
                    .px(px(12.))
                    .py(px(10.))
                    .text_size(px(text::XS))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(t("host.tools_dialogs.group_moderation.rail_title", cx).to_uppercase()),
            );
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
                Some(&self.list_error.clone()),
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
                for group in &self.groups {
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
                            .child(text_col),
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
        let main = self.main(window, cx);
        page_scaffold(true)
            .child(header)
            .child(page_body().child(div().flex().flex_1().min_h_0().child(rail).child(main)))
    }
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
    fn group_id_param() {
        let mut params = std::collections::HashMap::new();
        assert_eq!(route_group_id(&params), None);
        params.insert("groupId".to_string(), " ".to_string());
        assert_eq!(route_group_id(&params), None);
        params.insert("groupId".to_string(), "grp_1".to_string());
        assert_eq!(route_group_id(&params).as_deref(), Some("grp_1"));
    }
}
