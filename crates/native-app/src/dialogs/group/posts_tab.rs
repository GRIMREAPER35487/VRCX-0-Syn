//! The group dialog's `posts` tab: the toolbar (`ToolbarStatus`,
//! `ToolbarSearch`) and `RowList` of `PostCard`s with their day dividers
//! (`GroupRowList.tsx`: `PostList`, `PostCard`, `PostBody`,
//! `GroupPostUserButton`), over `groupProfileRepository.getAllGroupPosts`
//! and `filterGroupPosts`. The post editor (`GroupPostEditorDialog`) is
//! [`super::post_editor`]: the edit and delete buttons open it or its confirm.

use std::collections::{HashMap, HashSet};

use gpui::{
    div, prelude::*, AnyElement, App, Context, ElementId, Entity, FontWeight, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_application::social::VrchatGroupPagedInput;
use vrcx_0_native_kit::components::{
    alert, icon, separator, spinner_sized, AlertVariant, Button, ButtonSize, ButtonVariant,
};
use vrcx_0_native_kit::dates::{
    format_date_filter_or_fallback, format_date_time, format_relative_time, local, parse_date,
    DateFilter, DateOptions, MinUnit, MonthStyle, Numeric, RelativeStyle,
};
use vrcx_0_native_kit::entity_dialog::entity_dialog_tab_content;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::layout::Empty;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{toolbar_search_state, toolbar_status, ToolbarSearch};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text_features, theme};

use super::{response_json, s, strings, GroupDialog};
use crate::entity::actions::{image_preview, open_user};
use crate::entity::group_event::time_ms as timestamp_ms;
use crate::entity::json::first_text;
use crate::entity::text::{date_prefs, translatable_text, Density};
use crate::entity::user::image_url;

/// `VRCHAT_API_DEFAULT_PAGE_SIZE` and `VRCHAT_PROFILE_MAX_PAGES`.
const PAGE_SIZE: i32 = 100;
const MAX_PAGES: i32 = 50;

/// `POST_EDIT_THRESHOLD_MS`.
const POST_EDIT_THRESHOLD_MS: i64 = 60_000;

#[derive(Clone, Debug, Default, PartialEq)]
enum Status {
    #[default]
    Idle,
    Running,
    Ready,
    Error(String),
}

/// This tab's state, kept on the dialog (`GroupDialog::posts`).
#[derive(Default)]
pub(super) struct PostsState {
    status: Status,
    generation: u64,
    /// `remoteData.posts`.
    rows: Vec<Value>,
    /// `search.posts`.
    query: String,
    search: Option<Entity<InputState>>,
    _search_sub: Option<Subscription>,
    /// `PostBody`'s expanded posts, by post id.
    expanded: HashSet<String>,
}

impl GroupDialog {
    /// `loadTab('posts')`: `getAllGroupPosts` (`collectPages` of
    /// `getGroupPosts`, rows under `posts`).
    pub(super) fn reload_posts(&mut self, cx: &mut Context<Self>) {
        self.load_posts(cx);
    }

    /// Reads the posts again if they were read before.
    pub(super) fn reload_loaded_posts(&mut self, cx: &mut Context<Self>) {
        if self.posts.status != Status::Idle {
            self.load_posts(cx);
        }
    }

    /// A failed load starts over when the tab is drawn again.
    pub(super) fn retry_posts(&mut self) {
        if matches!(self.posts.status, Status::Error(_)) {
            self.posts.status = Status::Idle;
        }
    }

    /// The newest post, the Overview's announcement.
    pub(super) fn latest_post(&self) -> Option<&Value> {
        self.posts.rows.first()
    }

    /// `setRemoteData` after a delete: drops the post's row.
    pub(super) fn posts_remove(&mut self, post_id: &str) {
        self.posts.rows.retain(|row| s(Some(row), "id") != post_id);
    }

    fn load_posts(&mut self, cx: &mut Context<Self>) {
        self.posts.status = Status::Running;
        self.posts.generation += 1;
        let generation = self.posts.generation;
        let group_id = self.group_id.clone();
        self.run(
            cx,
            move |h| async move {
                let mut rows: Vec<Value> = Vec::new();
                for page in 0..MAX_PAGES {
                    let input = VrchatGroupPagedInput {
                        group_id: group_id.clone(),
                        n: PAGE_SIZE,
                        offset: page * PAGE_SIZE,
                    };
                    let response = h.groups().posts(input).await.map_err(|e| e.to_string())?;
                    let json = response_json(&response, "VRChat group request failed")?;
                    // `responseRows(json, 'posts')`.
                    let next: Vec<Value> = match &json {
                        Value::Array(a) => a.clone(),
                        other => other
                            .get("posts")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default(),
                    };
                    let count = next.len() as i32;
                    rows.extend(next);
                    if count < PAGE_SIZE {
                        break;
                    }
                }
                Ok::<Vec<Value>, String>(rows)
            },
            move |d, result, cx| {
                if d.posts.generation != generation {
                    return;
                }
                match result {
                    Ok(rows) => {
                        d.posts.rows = rows;
                        d.posts.status = Status::Ready;
                    }
                    // A reload that fails keeps the posts shown.
                    Err(_) if !d.posts.rows.is_empty() => d.posts.status = Status::Ready,
                    Err(message) => {
                        d.posts.status = Status::Error(if message.trim().is_empty() {
                            "Failed to load tab data.".into()
                        } else {
                            message
                        });
                    }
                }
                cx.notify();
            },
        );
    }
}

/// `filterGroupPosts`: the posts whose title, text or author id holds the
/// query.
fn filter_posts(rows: &[Value], query: &str) -> Vec<Value> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return rows.to_vec();
    }
    rows.iter()
        .filter(|post| {
            ["title", "text", "authorId"].iter().any(|key| {
                post.get(*key)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&query)
            })
        })
        .cloned()
        .collect()
}

/// `getGroupRowRawImage`: the latest version's file url, else the row's own
/// image fields.
fn raw_image(post: &Value) -> String {
    let latest_file = post
        .get("versions")
        .and_then(Value::as_array)
        .and_then(|v| v.last())
        .and_then(|v| v.get("file"));
    first_text([
        s(latest_file, "url"),
        s(Some(post), "imageUrl"),
        s(Some(post), "thumbnailImageUrl"),
        s(Some(post), "iconUrl"),
        s(Some(post), "fileUrl"),
        s(Some(post), "url"),
    ])
}

/// `postDayKey` (`toDateString`, in the system time zone).
fn day_key(value: &str) -> String {
    timestamp_ms(value)
        .and_then(|_| parse_date(value))
        .map(|ts| local(ts).date().to_string())
        .unwrap_or_default()
}

/// `getGroupRoleNameMap`.
fn role_names(group: Option<&Value>) -> HashMap<String, String> {
    group
        .and_then(|g| g.get("roles"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|role| {
            let id = s(Some(role), "id");
            if id.is_empty() {
                return None;
            }
            Some((id.to_string(), first_text([s(Some(role), "name"), "Role"])))
        })
        .collect()
}

/// `GroupPostUserButton`: a label and the user's name, opening their dialog;
/// nothing without a known name that is not the id.
fn user_button(
    d: &GroupDialog,
    id: impl Into<ElementId>,
    user_id: &str,
    display_name: &str,
    label: Option<SharedString>,
    cx: &App,
) -> Option<AnyElement> {
    if user_id.is_empty() {
        return None;
    }
    let name = if display_name.is_empty() {
        d.session
            .read(cx)
            .roster
            .friends
            .get(user_id)
            .map(|f| f.display_name.clone())
            .unwrap_or_default()
    } else {
        display_name.to_string()
    };
    if name.is_empty() || name == user_id {
        return None;
    }
    let p = theme(cx).palette().clone();
    let target = (user_id.to_string(), name.clone());
    Some(
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(4.))
            .children(label)
            .child(
                div()
                    .id(id)
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.get("foreground"))
                    .on_click(move |_, window, cx| open_user(target.clone(), window, cx))
                    .child(name),
            )
            .into_any_element(),
    )
}

pub(super) fn posts_tab(
    d: &mut GroupDialog,
    this: &Entity<GroupDialog>,
    window: &mut Window,
    cx: &mut Context<GroupDialog>,
) -> AnyElement {
    // `loadPostsForTarget`, lazily: the first time the tab is drawn.
    if d.posts.status == Status::Idle {
        d.load_posts(cx);
    }
    // `ToolbarSearch` over `search.posts`.
    if d.posts.search.is_none() {
        let placeholder = t("dialog.group.posts.search_placeholder", cx).to_string();
        let state = toolbar_search_state(Some(&placeholder), window, cx);
        d.subscribe_posts_search(&state, window, cx);
        d.posts.search = Some(state);
    }
    let search = d.posts.search.clone().expect("created above");

    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let filtered = filter_posts(&d.posts.rows, &d.posts.query);
    let status = format!(
        "{}/{} {}",
        filtered.len(),
        d.posts.rows.len(),
        t("dialog.group.posts.header", cx)
    );
    let toolbar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(
            toolbar_status(status, cx)
                .mr_auto()
                .font_features(text_features(&["tnum"])),
        )
        .child(ToolbarSearch::new("group-dialog-posts-search", &search));

    // `RowList`.
    let list: AnyElement = match d.posts.status.clone() {
        Status::Idle | Status::Running if d.posts.rows.is_empty() => div()
            .flex()
            .min_h(px(128.))
            .items_center()
            .justify_center()
            .gap(px(8.))
            .text_size(px(14.))
            .text_color(muted)
            .child(spinner_sized("group-dialog-posts-loading", 16., muted))
            .child(t("dialog.group.loading.loading", cx))
            .into_any_element(),
        Status::Error(message) => {
            alert(message, "", AlertVariant::Destructive, cx).into_any_element()
        }
        _ if filtered.is_empty() => Empty::new("No posts")
            .description("No matching entries.")
            .bordered()
            .min_h(px(128.))
            .into_any_element(),
        _ => post_list(d, this, &filtered, window, cx),
    };

    entity_dialog_tab_content("group-dialog-posts", window, cx)
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(toolbar)
        .child(list)
        .into_any_element()
}

impl GroupDialog {
    /// `onValueChange` of the posts search.
    fn subscribe_posts_search(
        &mut self,
        state: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.posts._search_sub =
            Some(
                cx.subscribe_in(state, window, |d, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        d.posts.query = input.read(cx).value().to_string();
                        cx.notify();
                    }
                }),
            );
    }
}

/// `PostList`: the cards, a day divider before each new day.
fn post_list(
    d: &GroupDialog,
    this: &Entity<GroupDialog>,
    rows: &[Value],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let muted = theme(cx).palette().get("muted-foreground");
    let prefs = date_prefs(d.session.read(cx));
    let roles = role_names(d.group.as_ref());
    let can_manage = d.view(cx).can_manage_posts;
    let day_options = DateOptions::new()
        .year(Numeric::Numeric)
        .month(MonthStyle::Long)
        .day(Numeric::Numeric);
    let mut children: Vec<AnyElement> = Vec::new();
    for (index, post) in rows.iter().enumerate() {
        let created = s(Some(post), "createdAt");
        let key = day_key(created);
        let previous = index
            .checked_sub(1)
            .map(|i| day_key(s(Some(&rows[i]), "createdAt")))
            .unwrap_or_default();
        if !key.is_empty() && key != previous {
            children.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(2.))
                    .when(index > 0, |el| el.mt(px(6.)))
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(format_date_time(created, &day_options, &prefs, None, ""))
                    .child(div().flex_1().child(separator(cx)))
                    .into_any_element(),
            );
        }
        children.push(post_card(
            d, this, index, post, &roles, can_manage, window, cx,
        ));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .children(children)
        .into_any_element()
}

/// `PostCard`.
#[allow(clippy::too_many_arguments)]
fn post_card(
    d: &GroupDialog,
    this: &Entity<GroupDialog>,
    index: usize,
    post: &Value,
    roles: &HashMap<String, String>,
    can_manage: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let muted = p.get("muted-foreground");
    let prefs = date_prefs(d.session.read(cx));
    let endpoint = d.session.read(cx).endpoint.clone();
    let a = Some(post);
    let post_id = s(a, "id").to_string();
    let title = first_text([s(a, "title"), "Post"]);
    let created = s(a, "createdAt");
    let updated = s(a, "updatedAt");
    let author_id = s(a, "authorId").to_string();
    let editor_id = s(a, "editorId").to_string();
    let edited = matches!(
        (timestamp_ms(created), timestamp_ms(updated)),
        (Some(c), Some(u)) if u - c > POST_EDIT_THRESHOLD_MS
    );
    let role_labels: Vec<String> = strings(a, "roleIds")
        .into_iter()
        .map(|id| roles.get(&id).cloned().unwrap_or(id))
        .collect();
    let group_name = format!("group-dialog-post-{index}");
    let long =
        |value: &str| format_date_filter_or_fallback(value, DateFilter::Long, &prefs, "", value);

    // `TranslatableText`.
    let parts = translatable_text(
        (
            ElementId::from("group-dialog-post-translation"),
            SharedString::from(post_id.clone()),
        ),
        s(a, "text"),
        &post_id,
        Density::Icon,
        window,
        cx,
    );

    // The meta line: author, age, edited, editor.
    let relative = |value: &str| {
        parse_date(&chrono::Utc::now().to_rfc3339())
            .map(|now| {
                format_relative_time(
                    value,
                    now,
                    &prefs.locale(),
                    RelativeStyle::Long,
                    MinUnit::Second,
                )
            })
            .unwrap_or_default()
    };
    let mut meta: Vec<AnyElement> = Vec::new();
    meta.extend(user_button(
        d,
        ("group-dialog-post-author", index),
        &author_id,
        s(a, "authorDisplayName"),
        None,
        cx,
    ));
    if !created.is_empty() {
        meta.push(
            hint_tooltip(
                ("group-dialog-post-created-tip", index),
                div()
                    .id(("group-dialog-post-created", index))
                    .child(relative(created)),
                long(created),
            )
            .into_any_element(),
        );
    }
    if edited {
        meta.push(
            hint_tooltip(
                ("group-dialog-post-edited-tip", index),
                div()
                    .id(("group-dialog-post-edited", index))
                    .child(format!("\u{b7} {}", t("dialog.group.posts.edited", cx))),
                format!("{}{}", t("dialog.group.posts.edited_at", cx), long(updated)),
            )
            .into_any_element(),
        );
    }
    if edited && !editor_id.is_empty() && editor_id != author_id {
        meta.extend(user_button(
            d,
            ("group-dialog-post-editor", index),
            &editor_id,
            s(a, "editorDisplayName"),
            Some(t("dialog.group.posts.edited_by", cx)),
            cx,
        ));
    }

    // The role badge (`Badge variant="outline"` with an eye icon).
    let roles_badge = (!role_labels.is_empty()).then(|| {
        let joined = role_labels.join(", ");
        hint_tooltip(
            ("group-dialog-post-roles-tip", index),
            div()
                .id(("group-dialog-post-roles", index))
                .flex()
                .items_center()
                .gap(px(4.))
                .max_w(px(192.))
                .h(px(20.))
                .px(px(8.))
                .rounded_full()
                .border_1()
                .border_color(p.get("border"))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("foreground"))
                .child(icon("eye", 12., p.get("foreground")))
                .child(div().min_w_0().truncate().child(joined.clone())),
            format!("{}{}", t("dialog.group.posts.visibility", cx), joined),
        )
    });

    // The edit and delete buttons (`canManagePosts`), shown on hover.
    let manage = can_manage.then(|| {
        let edit_label = t("common.actions.edit", cx);
        let delete_label = t("common.actions.delete", cx);
        div()
            .flex()
            .items_center()
            .child(hint_tooltip(
                ("group-dialog-post-edit-tip", index),
                Button::new(("group-dialog-post-edit", index), "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("pencil")
                    .on_click({
                        let (group, post) = (this.clone(), post.clone());
                        move |_, window, cx| {
                            super::post_editor::open_edit(&group, &post, window, cx)
                        }
                    }),
                edit_label,
            ))
            .child(hint_tooltip(
                ("group-dialog-post-delete-tip", index),
                Button::new(("group-dialog-post-delete", index), "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::IconSm)
                    .icon("trash-2")
                    .text_color(p.get("destructive"))
                    .on_click({
                        let (group, post) = (this.clone(), post.clone());
                        move |_, window, cx| {
                            super::post_editor::delete_post(&group, &post, window, cx)
                        }
                    }),
                delete_label,
            ))
    });

    // `PostBody`.
    let body = parts.text.clone();
    let body_element = (!body.is_empty()).then(|| {
        let expanded = d.posts.expanded.contains(&post_id) || parts.is_translated;
        let overflowing = body.chars().count() > 4 * 70 || body.lines().count() > 4;
        let toggle_this = this.clone();
        let toggle_id = post_id.clone();
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .children(parts.meta)
            .child(
                div()
                    .mt(px(4.))
                    .text_size(px(13.))
                    .line_height(px(13. * 1.625))
                    .text_color(muted)
                    .when(!expanded, |el| el.line_clamp(4))
                    .child(body.clone()),
            )
            .when(overflowing && !parts.is_translated, |el| {
                el.child(
                    div().mt(px(4.)).ml(px(-8.)).child(
                        Button::new(
                            ("group-dialog-post-expand", index),
                            t(
                                if expanded {
                                    "dialog.group.posts.collapse"
                                } else {
                                    "dialog.group.posts.expand"
                                },
                                cx,
                            ),
                        )
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs)
                        .text_color(muted)
                        .on_click(move |_, _, cx| {
                            let id = toggle_id.clone();
                            toggle_this.update(cx, |d, cx| {
                                if !d.posts.expanded.remove(&id) {
                                    d.posts.expanded.insert(id);
                                }
                                cx.notify();
                            })
                        }),
                    ),
                )
            })
    });

    // The image button (`size-24 rounded-md border object-cover`).
    let raw = raw_image(post);
    let image = (!raw.is_empty()).then(|| {
        let preview = image_url(&raw, 1024, &endpoint);
        let preview_title = title.clone();
        div()
            .id(("group-dialog-post-image", index))
            .flex_none()
            .self_start()
            .size(px(96.))
            .overflow_hidden()
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                image_preview((preview.clone(), preview_title.clone()), window, cx)
            })
            .child(
                RemoteImage::new(image_url(&raw, 256, &endpoint))
                    .size_hint(96.)
                    .rounded(6.),
            )
    });

    let header = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.))
        .text_color(muted)
        .child(
            div()
                .flex()
                .flex_wrap()
                .min_w_0()
                .items_center()
                .gap_x(px(8.))
                .gap_y(px(4.))
                .children(meta),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .ml_auto()
                .children(roles_badge)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .opacity(0.)
                        .group_hover(group_name.clone(), |s| s.opacity(1.))
                        .children(parts.action)
                        .children(manage),
                ),
        );

    div()
        .group(group_name)
        .rounded(radius_lg())
        .border_1()
        .border_color(p.get("border"))
        .bg(p.get("card"))
        .px(px(16.))
        .py(px(12.))
        .hover(|s| s.border_color(p.alpha("foreground", 20.)))
        .child(header)
        .child(
            div()
                .flex()
                .mt(px(8.))
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(15.))
                                .line_height(px(15. * 1.375))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.get("foreground"))
                                .child(title),
                        )
                        .children(body_element)
                        .children(parts.error),
                )
                .children(image),
        )
        .into_any_element()
}
