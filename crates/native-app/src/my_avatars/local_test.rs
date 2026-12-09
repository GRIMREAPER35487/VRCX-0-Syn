//! `LocalTestAvatarsDialog.tsx`: the local test avatars (`.vrca` files
//! VRChat keeps on disk), searchable and deletable.

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, Pixels, Size, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_host_desktop::local_test_avatars::{self, LocalTestAvatarOutput};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::DateFilter;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::layout::{user_facing_error, Empty, EmptyVariant};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::loading_state;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use crate::dialogs::host;
use crate::dialogs::settings_integration_ui::header;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::entity::text::TimestampText;
use crate::session::Session;

const DIALOG: &str = "my-avatars-local-test";

/// `sm:max-w-xl`.
fn width(viewport: Size<Pixels>) -> f32 {
    576f32.min(f32::from(viewport.width) - 32.)
}

/// `formatBytes`.
pub(super) fn format_bytes(value: f64) -> String {
    if !value.is_finite() || value <= 0. {
        return "0 B".to_string();
    }
    let units = ["B", "KB", "MB", "GB"];
    let mut size = value;
    let mut unit = 0;
    while size >= 1024. && unit < units.len() - 1 {
        size /= 1024.;
        unit += 1;
    }
    let digits = if size >= 10. || unit == 0 { 0 } else { 1 };
    format!("{size:.digits$} {}", units[unit])
}

/// `LoadState`.
enum Load {
    Loading,
    Ready(Vec<LocalTestAvatarOutput>),
    Error(String),
}

struct LocalTestDialog {
    load: Load,
    input: Entity<InputState>,
    query: String,
    deleting: String,
    _subscription: Subscription,
}

/// Opens the dialog (`LocalTestAvatarsButton`'s `setOpen(true)`) and
/// lists the files.
pub(crate) fn open(_session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let input = input_state(&t("common.actions.search", cx), "", window, cx);
    let dialog = cx.new(|cx| {
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this: &mut LocalTestDialog, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = input.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        LocalTestDialog {
            load: Load::Loading,
            input: input.clone(),
            query: String::new(),
            deleting: String::new(),
            _subscription: subscription,
        }
    });
    let weak = dialog.downgrade();
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async { local_test_avatars::list().map_err(|e| e.to_string()) })
            .await;
        let _ = weak.update(cx, |d, cx| {
            d.load = match result {
                Ok(rows) => Load::Ready(rows),
                Err(e) => Load::Error(e),
            };
            cx.notify();
        });
    })
    .detach();
    host::open(DIALOG, dialog, host::DialogSpec::popover(width), window, cx);
}

impl LocalTestDialog {
    /// `handleDelete`.
    fn delete(
        &mut self,
        avatar: LocalTestAvatarOutput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = Confirm {
            title: t_with(
                "view.my_avatars.modal.delete_local_test_avatar",
                &[("value", avatar.name.clone())],
                cx,
            )
            .to_string(),
            description: t(
                "view.my_avatars.modal.delete_local_test_avatar_description",
                cx,
            )
            .to_string(),
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let weak = cx.weak_entity();
        confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                let file_name = avatar.file_name.clone();
                let _ = weak.update(cx, |d, cx| {
                    d.deleting = file_name.clone();
                    cx.notify();
                });
                let weak = weak.clone();
                cx.spawn(async move |cx| {
                    let name = file_name.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            local_test_avatars::delete(&name).map_err(|e| e.to_string())
                        })
                        .await;
                    let _ = weak.update(cx, |d, cx| {
                        d.deleting.clear();
                        match result {
                            Ok(()) => {
                                if let Load::Ready(rows) = &mut d.load {
                                    rows.retain(|r| r.file_name != file_name);
                                }
                            }
                            Err(e) => {
                                let title = t(
                                    "view.my_avatars.toast.failed_to_delete_local_test_avatar",
                                    cx,
                                );
                                let detail = user_facing_error(&e, "");
                                toast(
                                    ToastKind::Error,
                                    if detail.is_empty() {
                                        title.to_string()
                                    } else {
                                        format!("{title}: {detail}")
                                    },
                                    cx,
                                );
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            },
            window,
            cx,
        );
    }
}

impl Render for LocalTestDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let head = header(
            t("view.my_avatars.label.local_test_avatars", cx),
            t("view.my_avatars.label.local_test_avatars_description", cx),
            cx,
        );
        let query = self.query.trim().to_lowercase();
        let body: AnyElement = match &self.load {
            Load::Loading => loading_state("my-avatars-local-loading", "", EmptyVariant::Panel, cx)
                .into_any_element(),
            Load::Error(error) => Empty::new(t(
                "view.my_avatars.error.local_test_avatars_failed_to_load",
                cx,
            ))
            .variant(EmptyVariant::Panel)
            .description(user_facing_error(error, ""))
            .into_any_element(),
            Load::Ready(rows) if rows.is_empty() => {
                Empty::new(t("view.my_avatars.empty.no_local_test_avatars", cx))
                    .variant(EmptyVariant::Panel)
                    .icon("flask-conical")
                    .description(t("view.my_avatars.empty.local_test_avatars_hint", cx))
                    .into_any_element()
            }
            Load::Ready(rows) => {
                let shown: Vec<&LocalTestAvatarOutput> = rows
                    .iter()
                    .filter(|r| r.name.to_lowercase().contains(&query))
                    .collect();
                let search = TextInput::new(&self.input);
                let list: AnyElement = if shown.is_empty() {
                    Empty::new(t(
                        "view.my_avatars.empty.no_local_test_avatars_match_the_search",
                        cx,
                    ))
                    .variant(EmptyVariant::Panel)
                    .icon("search-x")
                    .into_any_element()
                } else {
                    let (smooth_scroll, smooth_glide) =
                        vrcx_0_native_kit::smooth_scroll::smooth_parts(
                            "local-test-list",
                            window,
                            cx,
                        );
                    let items = shown.iter().enumerate().map(|(i, avatar)| {
                        let size = format_bytes(avatar.size as f64);
                        let modified = avatar.modified_at.clone().filter(|m| !m.is_empty());
                        let busy = self.deleting == avatar.file_name;
                        let target = (*avatar).clone();
                        let delete = Button::new(format!("my-avatars-local-delete-{i}"), "")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconSm)
                            .icon("trash-2")
                            .loading(busy)
                            .disabled(!self.deleting.is_empty())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.delete(target.clone(), window, cx)
                            }));
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(p.get("border"))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(text::SM))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .child(avatar.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(text::XS))
                                            .text_color(p.get("muted-foreground"))
                                            .flex()
                                            .gap(px(4.))
                                            .child(size)
                                            .children(modified.map(|m| {
                                                div().child("·").child(
                                                    TimestampText::new(
                                                        format!("my-avatars-local-time-{i}"),
                                                        m,
                                                    )
                                                    .format(DateFilter::Long),
                                                )
                                            })),
                                    ),
                            )
                            .child(hint_tooltip(
                                format!("my-avatars-local-delete-tip-{i}"),
                                delete,
                                t("common.actions.delete", cx),
                            ))
                    });
                    div()
                        .id("my-avatars-local-list")
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .max_h(px(420.))
                        .overflow_y_scroll()
                        .track_scroll(&smooth_scroll)
                        .child(smooth_glide)
                        .children(items)
                        .into_any_element()
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(search)
                    .child(list)
                    .into_any_element()
            }
        };
        div().flex().flex_col().gap(px(16.)).child(head).child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::format_bytes;

    #[test]
    fn bytes_use_one_decimal_below_ten() {
        assert_eq!(format_bytes(0.), "0 B");
        assert_eq!(format_bytes(-5.), "0 B");
        assert_eq!(format_bytes(512.), "512 B");
        assert_eq!(format_bytes(1536.), "1.5 KB");
        assert_eq!(format_bytes(10. * 1024.), "10 KB");
        assert_eq!(format_bytes(5. * 1024. * 1024. * 1024.), "5.0 GB");
        assert_eq!(format_bytes(2048. * 1024. * 1024. * 1024.), "2048 GB");
    }
}
