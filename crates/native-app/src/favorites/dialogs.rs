//! `FavoriteExportDialog` and `FavoriteShareCollectionDialog`, on the app's
//! dialog stack, and the page's openers for them.

use gpui::{
    div, prelude::*, AnyElement, Context, Entity, FontWeight, SharedString, Subscription,
    WeakEntity, Window,
};
use gpui_component::input::InputState;
use serde_json::{json, Value};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant, Checkbox, Switch};
use vrcx_0_native_kit::forms::label;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::bulk::{share_world_ids, ShareWorldIds, SHARE_WORLD_CAP};
use super::data::DetailsStatus;
use super::export::{
    build_csv, field_options, ExportItem, Field, EXPORT_ALL_VALUE, EXPORT_NONE_VALUE,
};
use super::load::error_title;
use super::model::{GroupView, Item, Source};
use super::{FavoritesPage, Kind};
use crate::dialogs::host::{self, DialogSpec};
use crate::entity::actions::{self, toast};

const EXPORT_ID: &str = "favorites-export";
const SHARE_ID: &str = "favorites-share-collection";

fn group_count(group: &GroupView) -> String {
    if group.capacity > 0 {
        format!("{}/{}", group.count, group.capacity)
    } else {
        group.count.to_string()
    }
}

impl FavoritesPage {
    /// `exportCurrentFavorites`.
    pub(crate) fn open_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view.all_items.is_empty() {
            toast(
                ToastKind::Error,
                t("view.favorite.empty.no_favorites_available_to_export", cx),
                cx,
            );
            return;
        }
        let page = cx.weak_entity();
        let kind = self.kind;
        let dialog = cx.new(|_| ExportDialog {
            page,
            kind,
            fields: field_options(kind).iter().map(|o| o.value).collect(),
            remote: 0,
            local: 0,
        });
        host::open(
            EXPORT_ID,
            dialog,
            DialogSpec::popover(|viewport| 768f32.min(f32::from(viewport.width) - 32.)),
            window,
            cx,
        );
    }

    /// `handleShareCollectionGroup`: checks the group and opens the dialog.
    pub(crate) fn open_share(
        &mut self,
        group: Option<GroupView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = group.filter(|_| self.kind == Kind::World) else {
            return;
        };
        let items = self.view.group_items(&group).to_vec();
        let shared = share_world_ids(&items);
        if shared.total_world_ids > SHARE_WORLD_CAP {
            toast(
                ToastKind::Error,
                t_with(
                    "view.favorite.share_collection.toast.too_many",
                    &[("cap", SHARE_WORLD_CAP.to_string())],
                    cx,
                ),
                cx,
            );
            return;
        }
        let page = cx.weak_entity();
        let session = self.session.clone();
        let title = input_state(
            &t("view.favorite.share_collection.label.title", cx),
            &group.label,
            window,
            cx,
        );
        let dialog = cx.new(|cx| ShareDialog {
            page,
            session,
            subscription: cx.observe(&title, |_, _, cx| cx.notify()),
            title,
            group,
            items,
            listed: false,
            include_notes: false,
            sharing: false,
            result: None,
        });
        host::open(
            SHARE_ID,
            dialog,
            DialogSpec::popover(|viewport| 672f32.min(f32::from(viewport.width) - 32.)),
            window,
            cx,
        );
    }

    /// `handleOpenManageShares`.
    pub(crate) fn open_manage(&mut self, cx: &mut Context<Self>) {
        open_manage_shares(&self.session, cx);
    }
}

/// `appShareCollectionOpenManage`.
fn open_manage_shares(session: &Entity<crate::session::Session>, cx: &mut gpui::App) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    cx.spawn(async move |cx| {
        let result = backend
            .call_async(|h| async move {
                h.open_shared_collection_manager()
                    .await
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|| Err("runtime stopped".into()));
        if let Err(message) = result {
            cx.update(|cx| {
                let title = error_title(
                    &message,
                    "view.favorite.share_collection.toast.open_manage_failed",
                    cx,
                );
                toast(ToastKind::Error, title, cx);
            });
        }
    })
    .detach();
}

/// A dialog's title and description.
fn header(title: String, description: String, cx: &gpui::App) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(text::BASE))
                .line_height(px(text::BASE))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(
            div()
                .text_size(px(text::SM))
                .text_color(p.get("muted-foreground"))
                .child(description),
        )
        .into_any_element()
}

// ------------------------------------------------------------ Export

struct ExportDialog {
    page: WeakEntity<FavoritesPage>,
    kind: Kind,
    fields: Vec<Field>,
    /// 0 is every VRChat favourite, then the groups.
    remote: usize,
    /// 0 is no local group, then the groups.
    local: usize,
}

impl ExportDialog {
    /// The items of the chosen groups, VRChat first.
    fn items(&self, page: &FavoritesPage) -> Vec<Item> {
        let view = &page.view;
        let mut items: Vec<Item> = Vec::new();
        if self.remote == 0 {
            for group in &view.remote_groups {
                items.extend(view.group_items(group).iter().cloned());
            }
        } else if let Some(group) = view.remote_groups.get(self.remote - 1) {
            items.extend(view.group_items(group).iter().cloned());
        }
        if self.local > 0 {
            if let Some(group) = view.local_groups.get(self.local - 1) {
                items.extend(view.group_items(group).iter().cloned());
            }
        }
        items
    }
}

impl Render for ExportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.weak_entity();
        let Some(page) = self.page.upgrade() else {
            return div().into_any_element();
        };
        let page = page.read(cx);
        let kind = self.kind;
        let _ = (EXPORT_ALL_VALUE, EXPORT_NONE_VALUE);
        let items = self.items(page);
        let export_items: Vec<ExportItem> = items.iter().map(ExportItem::from).collect();
        let content = build_csv(&export_items, kind, Some(&self.fields));
        let loading = kind != Kind::Friend && page.data.details_status != DetailsStatus::Ready;
        let copy_disabled = loading || items.is_empty() || self.fields.is_empty();

        let title = format!(
            "{} {}{}",
            t("view.favorite.action.export_favorite", cx),
            kind.key(),
            t("common.time_units.s", cx)
        );
        let description = t(
            "view.favorite.label.review_the_csv_content_before_copying_it_to_the_clipboard",
            cx,
        )
        .to_string();

        let fields =
            div()
                .flex()
                .flex_wrap()
                .gap(px(12.))
                .children(field_options(kind).iter().map(|option| {
                    let (value, checked) = (option.value, self.fields.contains(&option.value));
                    let this = this.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(text::SM))
                        .child(
                            Checkbox::new(
                                format!("favorites-export-field-{}", option.label),
                                checked,
                            )
                            .on_change(move |on, _, cx| {
                                let _ = this.update(cx, |d, cx| {
                                    if on {
                                        if !d.fields.contains(&value) {
                                            d.fields.push(value);
                                        }
                                    } else {
                                        d.fields.retain(|f| *f != value);
                                    }
                                    cx.notify();
                                });
                            }),
                        )
                        .child(option.label)
                }));

        let mut remote_options: Vec<SharedString> =
            vec![t("view.favorite.label.all_vrchat_favorites", cx)];
        remote_options.extend(
            page.view
                .remote_groups
                .iter()
                .map(|g| SharedString::from(format!("{} ({})", g.label, group_count(g)))),
        );
        let mut local_options: Vec<SharedString> =
            vec![t("view.favorite.empty.no_local_group", cx)];
        local_options.extend(
            page.view
                .local_groups
                .iter()
                .map(|g| SharedString::from(format!("{} ({})", g.label, g.count))),
        );
        let (remote_this, local_this) = (this.clone(), this.clone());
        let selects = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                Select::new("favorites-export-remote", remote_options, self.remote, 208.)
                    .small()
                    .on_change(move |index, _, cx| {
                        let _ = remote_this.update(cx, |d, cx| {
                            d.remote = index;
                            cx.notify();
                        });
                    }),
            )
            .child(
                Select::new("favorites-export-local", local_options, self.local, 208.)
                    .small()
                    .on_change(move |index, _, cx| {
                        let _ = local_this.update(cx, |d, cx| {
                            d.local = index;
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .child(format!(
                        "{} {}",
                        items.len(),
                        t("view.favorite.label.item_s", cx)
                    )),
            );

        let preview = div()
            .id("favorites-export-preview")
            .h(px(320.))
            .smooth_scroll_y(window, cx)
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("input"))
            .px(px(10.))
            .py(px(8.))
            .font_family("monospace")
            .text_size(px(text::XS))
            .child(content.clone());

        let copy_content = content;
        let buttons = div()
            .flex()
            .justify_end()
            .gap(px(8.))
            .child(
                Button::new("favorites-export-close", t("common.actions.close", cx))
                    .variant(ButtonVariant::Outline)
                    .on_click(|_, window, cx| host::close(EXPORT_ID, window, cx)),
            )
            .child(
                Button::new("favorites-export-copy", t("common.actions.copy", cx))
                    .icon("copy")
                    .disabled(copy_disabled)
                    .on_click(move |_, _, cx| {
                        actions::copy_text(
                            &copy_content,
                            t("view.favorite.success.copied_favorite_export_data", cx),
                            cx,
                        )
                    }),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(title, description, cx))
            .child(fields)
            .child(selects)
            .child(preview)
            .child(buttons)
            .into_any_element()
    }
}

// ------------------------------------------------------------ Share

/// `ShareCollectionCreateResult`.
struct ShareResult {
    url: String,
    world_count: usize,
    /// Worlds the share skipped (`worldId`, name).
    skipped: Vec<(String, String)>,
    skipped_count: usize,
}

struct ShareDialog {
    page: WeakEntity<FavoritesPage>,
    session: Entity<crate::session::Session>,
    title: Entity<InputState>,
    group: GroupView,
    items: Vec<Item>,
    listed: bool,
    include_notes: bool,
    sharing: bool,
    result: Option<ShareResult>,
    subscription: Subscription,
}

impl ShareDialog {
    fn worlds(&self) -> ShareWorldIds {
        share_world_ids(&self.items)
    }

    fn details_loading(&self, cx: &gpui::App) -> bool {
        self.group.source == Source::Remote
            && self
                .page
                .upgrade()
                .is_some_and(|p| p.read(cx).data.details_status != DetailsStatus::Ready)
    }

    /// `createShare`.
    fn create(&mut self, cx: &mut Context<Self>) {
        if self.details_loading(cx) || self.sharing {
            return;
        }
        let worlds = self.worlds();
        if worlds.world_ids.is_empty() {
            toast(
                ToastKind::Error,
                t("view.favorite.share_collection.toast.no_worlds", cx),
                cx,
            );
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.sharing = true;
        host::set_busy(SHARE_ID, true, cx);
        cx.notify();
        let submitted = worlds.world_ids.len();
        let skipped_local = worlds.skipped.len();
        let input = json!({
            "title": self.title.read(cx).value().to_string(),
            "listed": self.listed,
            "includeNotes": self.include_notes,
            "worldIds": worlds.world_ids,
        });
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let input = serde_json::from_value(input).map_err(|e| e.to_string())?;
                    let output = h
                        .share_collection_create(input)
                        .await
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(output).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |dialog, cx| {
                dialog.sharing = false;
                host::set_busy(SHARE_ID, false, cx);
                match result {
                    Ok(output) => {
                        let world_count = output
                            .get("worldCount")
                            .and_then(Value::as_u64)
                            .unwrap_or_default() as usize;
                        dialog.result = Some(ShareResult {
                            url: output
                                .get("url")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            world_count,
                            skipped: output
                                .get("skippedWorlds")
                                .and_then(Value::as_array)
                                .map(|rows| {
                                    rows.iter()
                                        .map(|row| {
                                            let text = |k: &str| {
                                                row.get(k)
                                                    .and_then(Value::as_str)
                                                    .unwrap_or("")
                                                    .to_string()
                                            };
                                            (text("worldId"), text("name"))
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
                            skipped_count: skipped_local + submitted.saturating_sub(world_count),
                        });
                    }
                    Err(message) => {
                        let title = error_title(
                            &message,
                            "view.favorite.share_collection.toast.create_failed",
                            cx,
                        );
                        toast(ToastKind::Error, title, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// One option row: title and description with a switch.
    fn option(
        id: &'static str,
        title: SharedString,
        description: SharedString,
        checked: bool,
        disabled: bool,
        on_change: impl Fn(bool, &mut Window, &mut gpui::App) + 'static,
        cx: &gpui::App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        div()
            .flex()
            .flex_1()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.get("border"))
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(p.get("muted-foreground"))
                            .child(description),
                    ),
            )
            .child(
                Switch::new(id, checked)
                    .disabled(disabled)
                    .on_change(on_change),
            )
            .into_any_element()
    }
}

impl Render for ShareDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = &self.subscription;
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let this = cx.weak_entity();
        let dialog_title = t(
            if self.result.is_some() {
                "view.favorite.share_collection.success.title"
            } else {
                "view.favorite.share_collection.title"
            },
            cx,
        )
        .to_string();
        let description = match &self.result {
            Some(result) => t_with(
                "view.favorite.share_collection.success.description",
                &[("count", result.world_count.to_string())],
                cx,
            )
            .to_string(),
            None => t_with(
                "view.favorite.share_collection.subtitle",
                &[("group", self.group.label.clone())],
                cx,
            )
            .to_string(),
        };
        let head = header(dialog_title, description, cx);

        let body: AnyElement =
            if let Some(result) = &self.result {
                let url = result.url.clone();
                let url_field = div()
                    .flex()
                    .items_center()
                    .h(px(36.))
                    .px(px(10.))
                    .rounded(radius_md())
                    .border_1()
                    .border_color(p.get("input"))
                    .text_size(px(text::SM))
                    .overflow_hidden()
                    .child(div().truncate().child(url.clone()));
                let skipped = (result.skipped_count > 0).then(|| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(p.get("border"))
                        .p(px(12.))
                        .text_size(px(text::SM))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(icon("triangle-alert", 16., muted))
                                .child(t_with(
                                    "view.favorite.share_collection.success.skipped",
                                    &[("count", result.skipped_count.to_string())],
                                    cx,
                                )),
                        )
                        .children(
                            self.worlds()
                                .skipped
                                .iter()
                                .chain(result.skipped.iter())
                                .map(|(id, name)| {
                                    let world = if !name.trim().is_empty() {
                                        name.trim().to_string()
                                    } else if !id.is_empty() {
                                        id.clone()
                                    } else {
                                        t("view.favorites.empty.world_fallback", cx).to_string()
                                    };
                                    div().pl(px(8.)).child(format!(
                                    "\u{2022} {}",
                                    t_with(
                                        "view.favorite.share_collection.success.skipped_incomplete",
                                        &[("world", world)],
                                        cx,
                                    )
                                ))
                                })
                                .collect::<Vec<_>>(),
                        )
                });
                let (open_url, copy_url) = (url.clone(), url);
                let manage_session = self.session.clone();
                let this = this.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_color(p.get("status-online"))
                            .child(icon("circle-check", 20., p.get("status-online")))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(t("view.favorite.share_collection.success.ready", cx)),
                            ),
                    )
                    .children(skipped)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(label(
                                t("view.favorite.share_collection.label.share_url", cx),
                                cx,
                            ))
                            .child(url_field),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::new(
                                    "favorites-share-open",
                                    t("view.favorite.share_collection.action.open_share_page", cx),
                                )
                                .variant(ButtonVariant::Outline)
                                .icon("external-link")
                                .on_click(move |_, _, cx| cx.open_url(&open_url)),
                            )
                            .child(
                                Button::new(
                                    "favorites-share-copy",
                                    t("view.favorite.share_collection.action.copy_share_url", cx),
                                )
                                .icon("copy")
                                .on_click(move |_, _, cx| {
                                    actions::copy_text(
                                        &copy_url,
                                        t("view.favorite.share_collection.toast.copy_success", cx),
                                        cx,
                                    )
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .border_t_1()
                            .border_color(p.get("border"))
                            .pt(px(16.))
                            .child(
                                Button::new(
                                    "favorites-share-manage",
                                    t("view.favorite.share_collection.action.open_manage", cx),
                                )
                                .variant(ButtonVariant::Ghost)
                                .icon("external-link")
                                .on_click(move |_, _, cx| open_manage_shares(&manage_session, cx)),
                            )
                            .child(
                                Button::new(
                                    "favorites-share-done",
                                    t("view.favorite.share_collection.action.done", cx),
                                )
                                .variant(ButtonVariant::Outline)
                                .on_click(move |_, window, cx| {
                                    let _ = &this;
                                    host::close(SHARE_ID, window, cx)
                                }),
                            ),
                    )
                    .into_any_element()
            } else {
                let worlds = self.worlds();
                let loading = self.details_loading(cx);
                let title_empty = self.title.read(cx).value().trim().is_empty();
                let share_disabled =
                    self.sharing || loading || title_empty || worlds.world_ids.is_empty();
                let (listed_this, notes_this, create_this) =
                    (this.clone(), this.clone(), this.clone());
                div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(p.get("border"))
                        .p(px(12.))
                        .text_size(px(text::SM))
                        .child(icon("info", 16., muted))
                        .child(t(
                            "view.favorite.share_collection.label.account_connection",
                            cx,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(label(t("view.favorite.share_collection.label.title", cx), cx))
                        .child(TextInput::new(&self.title).disabled(self.sharing)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(12.))
                        .child(Self::option(
                            "favorites-share-listed",
                            t("view.favorite.share_collection.label.listed", cx),
                            t("view.favorite.share_collection.label.listed_description", cx),
                            self.listed,
                            self.sharing,
                            move |on, _, cx| {
                                let _ = listed_this.update(cx, |d, cx| {
                                    d.listed = on;
                                    cx.notify();
                                });
                            },
                            cx,
                        ))
                        .child(Self::option(
                            "favorites-share-notes",
                            t("view.favorite.share_collection.label.include_notes", cx),
                            t(
                                "view.favorite.share_collection.label.include_notes_description",
                                cx,
                            ),
                            self.include_notes,
                            self.sharing,
                            move |on, _, cx| {
                                let _ = notes_this.update(cx, |d, cx| {
                                    d.include_notes = on;
                                    cx.notify();
                                });
                            },
                            cx,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(text::XS))
                                .text_color(muted)
                                .child(t_with(
                                    "view.favorite.share_collection.label.worlds",
                                    &[
                                        ("count", worlds.world_ids.len().to_string()),
                                        ("total", worlds.total_world_ids.to_string()),
                                    ],
                                    cx,
                                ))
                                .when(worlds.truncated, |el| {
                                    el.child(t_with(
                                        "view.favorite.share_collection.label.truncated",
                                        &[("cap", SHARE_WORLD_CAP.to_string())],
                                        cx,
                                    ))
                                }),
                        )
                        .child(
                            Button::new(
                                "favorites-share-create",
                                t("view.favorite.share_collection.action.share", cx),
                            )
                            .size(ButtonSize::Default)
                            .icon("share-2")
                            .loading(self.sharing || loading)
                            .disabled(share_disabled)
                            .on_click(move |_, _, cx| {
                                let _ = create_this.update(cx, |d, cx| d.create(cx));
                            }),
                        ),
                )
                .into_any_element()
            };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(head)
            .child(body)
            .into_any_element()
    }
}
