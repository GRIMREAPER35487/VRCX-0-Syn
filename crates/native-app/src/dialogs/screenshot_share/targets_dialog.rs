//! `ScreenshotShareTargetsDialog.tsx`: the Discord webhooks (add, edit,
//! star for one-click send, delete) and the history of what was sent
//! (open the message, delete it from Discord).

use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, ScrollHandle, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use vrcx_0_core::screenshots::{
    ScreenshotShareFields, ScreenshotShareRecord, ScreenshotShareTarget, ScreenshotShareTargetInput,
};
use vrcx_0_native_kit::components::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Switch, Tabs,
};
use vrcx_0_native_kit::dates::format_compact_date_time;
use vrcx_0_native_kit::extras::MONO;
use vrcx_0_native_kit::forms::label;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::options::share_options;
use super::service;
use super::state::{self, error_text, ShareStore};
use super::ui::{
    content_width, dashed_note, dialog_title, footer_band, no_footer, scroll_area, width_lg,
};
use crate::dialogs::host;
use crate::entity::actions::toast;
use crate::entity::text::date_prefs;
use crate::session::Session;

const DIALOG: &str = "screenshot-share-targets";
/// `text-amber-400`.
const AMBER: u32 = 0xfbbf24;

/// `TargetDraft`.
struct Draft {
    id: Option<String>,
    name: Entity<InputState>,
    url: Entity<InputState>,
    fields: ScreenshotShareFields,
    quick: bool,
    _subscriptions: Vec<Subscription>,
}

/// `useScreenshotShareHistory`.
enum History {
    Loading,
    Failed,
    Ready(Vec<ScreenshotShareRecord>),
}

struct TargetsDialog {
    session: Entity<Session>,
    store: Entity<ShareStore>,
    tab: usize,
    draft: Option<Draft>,
    saving: bool,
    error: Option<String>,
    history: History,
    history_generation: u64,
    busy_id: Option<String>,
    history_scroll: ScrollHandle,
    _store_subscription: Subscription,
}

/// Opens the dialog (`ScreenshotShareTargetsDialog`).
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    service::ensure_targets(session, cx, |_| {});
    let store = state::store(cx);
    let dialog = cx.new(|cx| TargetsDialog {
        session: session.clone(),
        store: store.clone(),
        tab: 0,
        draft: None,
        saving: false,
        error: None,
        history: History::Loading,
        history_generation: 0,
        busy_id: None,
        history_scroll: ScrollHandle::new(),
        _store_subscription: cx.observe(&store, |_, _, cx| cx.notify()),
    });
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(width_lg).footer(move |_, cx| footer(&footer_dialog, cx)),
        window,
        cx,
    );
}

/// `newDraft` / `draftFromTarget`.
fn new_draft(
    target: Option<&ScreenshotShareTarget>,
    is_first: bool,
    window: &mut Window,
    cx: &mut Context<TargetsDialog>,
) -> Draft {
    let editing = target.is_some();
    let name = vrcx_0_native_kit::input::input_state(
        &t("view.tools.screenshot_share.targets.name_placeholder", cx),
        target.map_or("", |t| t.name.as_str()),
        window,
        cx,
    );
    let url_placeholder = if editing {
        t("view.tools.screenshot_share.targets.url_keep", cx).to_string()
    } else {
        "https://discord.com/api/webhooks/...".to_string()
    };
    let url = {
        let placeholder = url_placeholder;
        cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(placeholder)
        })
    };
    let subscriptions = [&name, &url]
        .into_iter()
        .map(|input| {
            cx.subscribe_in(input, window, |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        })
        .collect();
    Draft {
        id: target.map(|t| t.id.clone()),
        name,
        url,
        fields: target.map_or_else(ScreenshotShareFields::default, |t| t.fields),
        quick: target.map_or(is_first, |t| t.quick),
        _subscriptions: subscriptions,
    }
}

impl TargetsDialog {
    fn open_draft(&mut self, draft: Draft, cx: &mut Context<Self>) {
        self.error = None;
        self.draft = Some(draft);
        cx.notify();
    }

    fn can_save(&self, cx: &App) -> bool {
        let Some(draft) = &self.draft else {
            return false;
        };
        !draft.name.read(cx).value().trim().is_empty()
            && (draft.id.is_some() || !draft.url.read(cx).value().trim().is_empty())
    }

    /// `HistoryList`'s load.
    fn load_history(&mut self, cx: &mut Context<Self>) {
        self.history = History::Loading;
        self.history_generation += 1;
        let generation = self.history_generation;
        let task = service::load_history(&self.session, cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |d, cx| {
                if d.history_generation != generation {
                    return;
                }
                d.history = match result {
                    Ok(records) => History::Ready(records),
                    Err(error) => {
                        tracing::warn!("Failed to load screenshot share history: {error}");
                        History::Failed
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn set_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        if tab == 1 {
            self.load_history(cx);
        }
        cx.notify();
    }
}

/// `submit`.
fn submit(dialog: &Entity<TargetsDialog>, cx: &mut App) {
    let (session, input) = {
        let d = dialog.read(cx);
        let Some(draft) = &d.draft else {
            return;
        };
        let url = draft.url.read(cx).value().trim().to_string();
        (
            d.session.clone(),
            ScreenshotShareTargetInput {
                id: draft.id.clone(),
                name: draft.name.read(cx).value().trim().to_string(),
                url: (!url.is_empty()).then_some(url),
                fields: draft.fields,
                quick: draft.quick,
            },
        )
    };
    dialog.update(cx, |d, cx| {
        d.saving = true;
        d.error = None;
        cx.notify();
    });
    let task = service::save_target(&session, input, cx);
    let dialog = dialog.clone();
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            let text = result.as_ref().err().map(|error| error_text(error, cx));
            dialog.update(cx, |d, cx| {
                d.saving = false;
                match text {
                    None => d.draft = None,
                    Some(text) => d.error = Some(text),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// `toggleQuick`.
fn toggle_quick(dialog: &Entity<TargetsDialog>, target: &ScreenshotShareTarget, cx: &mut App) {
    let session = dialog.read(cx).session.clone();
    let input = ScreenshotShareTargetInput {
        id: Some(target.id.clone()),
        name: target.name.clone(),
        url: None,
        fields: target.fields,
        quick: !target.quick,
    };
    let task = service::save_target(&session, input, cx);
    cx.spawn(async move |cx| {
        if let Err(error) = task.await {
            cx.update(|cx| {
                let text = error_text(&error, cx);
                toast(ToastKind::Error, text, cx);
            });
        }
    })
    .detach();
}

/// `deleteTarget`.
fn delete_target(dialog: &Entity<TargetsDialog>, target: &ScreenshotShareTarget, cx: &mut App) {
    let session = dialog.read(cx).session.clone();
    let task = service::delete_target(&session, target.id.clone(), cx);
    cx.spawn(async move |cx| {
        if let Err(error) = task.await {
            cx.update(|cx| {
                let text = error_text(&error, cx);
                toast(ToastKind::Error, text, cx);
            });
        }
    })
    .detach();
}

/// `retract`.
fn retract(dialog: &Entity<TargetsDialog>, record: &ScreenshotShareRecord, cx: &mut App) {
    let session = dialog.read(cx).session.clone();
    dialog.update(cx, |d, cx| {
        d.busy_id = Some(record.id.clone());
        cx.notify();
    });
    let task = service::delete_record(&session, record.id.clone(), cx);
    let (dialog, id) = (dialog.clone(), record.id.clone());
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            if let Err(error) = &result {
                let title = t_with(
                    "view.tools.screenshot_share.undo_failed",
                    &[("reason", error_text(error, cx))],
                    cx,
                );
                toast(ToastKind::Error, title, cx);
            }
            dialog.update(cx, |d, cx| {
                d.busy_id = None;
                if result.is_ok() {
                    if let History::Ready(records) = &mut d.history {
                        records.retain(|record| record.id != id);
                    }
                }
                cx.notify();
            });
        });
    })
    .detach();
}

fn footer(dialog: &Entity<TargetsDialog>, cx: &App) -> AnyElement {
    let d = dialog.read(cx);
    if d.draft.is_none() {
        return no_footer();
    }
    let (cancel, save) = (dialog.clone(), dialog.clone());
    let disabled = d.saving || !d.can_save(cx);
    let saving = d.saving;
    footer_band(
        vec![
            Button::new("ss-target-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .disabled(saving)
                .on_click(move |_, _, cx| {
                    cancel.update(cx, |d, cx| {
                        d.draft = None;
                        cx.notify();
                    })
                })
                .into_any_element(),
            Button::new("ss-target-save", t("common.actions.save", cx))
                .size(ButtonSize::Sm)
                .disabled(disabled)
                .on_click(move |_, _, cx| submit(&save, cx))
                .into_any_element(),
        ],
        cx,
    )
}

impl TargetsDialog {
    /// `TargetRow`.
    fn target_row(
        &self,
        this: &Entity<Self>,
        target: &ScreenshotShareTarget,
        cx: &App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let (quick, edit, delete) = (this.clone(), this.clone(), this.clone());
        let for_quick = target.clone();
        let for_edit = target.clone();
        let for_delete = target.clone();
        let star = Button::new(format!("ss-target-quick-{}", target.id), "")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconSm)
            .icon("star")
            .text_color(if target.quick {
                gpui::rgb(AMBER).into()
            } else {
                p.get("foreground")
            })
            .on_click(move |_, _, cx| toggle_quick(&quick, &for_quick, cx));
        let edit_button = Button::new(format!("ss-target-edit-{}", target.id), "")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconSm)
            .icon("square-pen")
            .on_click(move |_, window, cx| {
                edit.update(cx, |d, cx| {
                    let draft = new_draft(Some(&for_edit), false, window, cx);
                    d.open_draft(draft, cx);
                })
            });
        let delete_button = Button::new(format!("ss-target-delete-{}", target.id), "")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::IconSm)
            .icon("trash-2")
            .on_click(move |_, _, cx| delete_target(&delete, &for_delete, cx));
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(6.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .child(hint_tooltip(
                format!("ss-target-quick-tip-{}", target.id),
                star,
                t("view.tools.screenshot_share.targets.quick", cx),
            ))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(text::SM))
                            .font_weight(FontWeight::MEDIUM)
                            .child(target.name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(MONO)
                            .text_size(px(text::XS))
                            .text_color(p.get("muted-foreground"))
                            .child(target.url_hint.clone()),
                    )
                    .children(target.invalid.then(|| {
                        Badge::new(t("view.tools.screenshot_share.targets.invalid", cx))
                            .variant(BadgeVariant::Destructive)
                    })),
            )
            .child(hint_tooltip(
                format!("ss-target-edit-tip-{}", target.id),
                edit_button,
                t("view.tools.screenshot_share.targets.edit", cx),
            ))
            .child(hint_tooltip(
                format!("ss-target-delete-tip-{}", target.id),
                delete_button,
                t("common.actions.delete", cx),
            ))
            .into_any_element()
    }

    /// `HistoryList`.
    fn history_list(&self, this: &Entity<Self>, window: &mut Window, cx: &mut App) -> AnyElement {
        let p = theme(cx).palette().clone();
        match &self.history {
            History::Failed => {
                let retry = this.clone();
                dashed_note(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.))
                        .child(t("view.tools.screenshot_share.history.load_failed", cx))
                        .child(
                            Button::new("ss-history-retry", t("common.action.retry", cx))
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::Sm)
                                .on_click(move |_, _, cx| {
                                    retry.update(cx, |d, cx| d.load_history(cx))
                                }),
                        ),
                    cx,
                )
                .into_any_element()
            }
            History::Loading => div().into_any_element(),
            History::Ready(records) if records.is_empty() => {
                dashed_note(t("view.tools.screenshot_share.history.empty", cx), cx)
                    .into_any_element()
            }
            History::Ready(records) => {
                let prefs = date_prefs(self.session.read(cx));
                let busy = self.busy_id.is_some();
                let rows = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(records.iter().map(|record| {
                        let retract_dialog = this.clone();
                        let for_retract = record.clone();
                        let url = record.message_url.clone();
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(12.))
                            .py(px(6.))
                            .rounded(radius_lg())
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
                                            .child(record.target_name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(text::XS))
                                            .text_color(p.get("muted-foreground"))
                                            .child(t_with(
                                                "view.tools.screenshot_share.history.summary",
                                                &[
                                                    (
                                                        "date",
                                                        format_compact_date_time(
                                                            record.sent_at.as_str(),
                                                            &prefs,
                                                        ),
                                                    ),
                                                    ("count", record.file_names.len().to_string()),
                                                ],
                                                cx,
                                            )),
                                    ),
                            )
                            .children(url.map(|url| {
                                hint_tooltip(
                                    format!("ss-history-open-tip-{}", record.id),
                                    Button::new(format!("ss-history-open-{}", record.id), "")
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::IconSm)
                                        .icon("external-link")
                                        .on_click(move |_, _, cx| service::open_link(&url, cx)),
                                    t("view.tools.screenshot_share.history.open", cx),
                                )
                            }))
                            .child(
                                Button::new(
                                    format!("ss-history-retract-{}", record.id),
                                    t("view.tools.screenshot_share.history.retract", cx),
                                )
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Sm)
                                .icon("undo-2")
                                .disabled(busy)
                                .on_click(move |_, _, cx| {
                                    retract(&retract_dialog, &for_retract, cx)
                                }),
                            )
                    }));
                // `max-h-[50vh]`.
                let max = css(window.viewport_size().height) * 0.5;
                scroll_area(
                    "screenshot-share-history",
                    &self.history_scroll,
                    max,
                    rows,
                    window,
                    cx,
                )
            }
        }
    }
}

impl Render for TargetsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");

        let header = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(dialog_title(match &self.draft {
                Some(draft) if draft.id.is_some() => {
                    t("view.tools.screenshot_share.targets.edit_title", cx)
                }
                Some(_) => t("view.tools.screenshot_share.targets.add_title", cx),
                None => t("view.tools.screenshot_share.targets.title", cx),
            }))
            .children(self.draft.is_none().then(|| {
                div()
                    .text_size(px(text::SM))
                    .text_color(muted)
                    .child(t("view.tools.screenshot_share.targets.description", cx))
            }));

        let body: AnyElement = match &self.draft {
            Some(draft) => {
                let width = content_width(window, 512.);
                let dialog = this.clone();
                let options = share_options(
                    "screenshot-share-target",
                    draft.fields,
                    self.saving,
                    width,
                    Rc::new(move |fields, _, cx| {
                        dialog.update(cx, |d, cx| {
                            if let Some(draft) = &mut d.draft {
                                draft.fields = fields;
                            }
                            cx.notify();
                        })
                    }),
                    cx,
                );
                let quick_dialog = this.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(label(t("view.tools.screenshot_share.targets.name", cx), cx))
                            .child(TextInput::new(&draft.name).disabled(self.saving)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(label(t("view.tools.screenshot_share.targets.url", cx), cx))
                            .child(TextInput::new(&draft.url).disabled(self.saving))
                            .child(
                                div()
                                    .text_size(px(text::XS))
                                    .text_color(muted)
                                    .child(t("view.tools.screenshot_share.targets.url_hint", cx)),
                            ),
                    )
                    .child(options)
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(12.))
                            .text_size(px(text::SM))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .child(t("view.tools.screenshot_share.targets.quick", cx))
                                    .child(div().text_size(px(text::XS)).text_color(muted).child(
                                        t("view.tools.screenshot_share.targets.quick_hint", cx),
                                    )),
                            )
                            .child(
                                Switch::new("ss-target-quick-switch", draft.quick).on_change(
                                    move |quick, _, cx| {
                                        quick_dialog.update(cx, |d, cx| {
                                            if let Some(draft) = &mut d.draft {
                                                draft.quick = quick;
                                            }
                                            cx.notify();
                                        })
                                    },
                                ),
                            ),
                    )
                    .children(self.error.clone().map(|error| {
                        div()
                            .text_size(px(text::XS))
                            .text_color(p.get("destructive"))
                            .child(error)
                    }))
                    .into_any_element()
            }
            None => {
                let tabs = {
                    let dialog = this.clone();
                    Tabs::new(
                        "ss-targets-tabs",
                        [
                            t("view.tools.screenshot_share.targets.tab_targets", cx),
                            t("view.tools.screenshot_share.targets.tab_history", cx),
                        ],
                    )
                    .selected(self.tab)
                    .on_select(move |index, _, cx| dialog.update(cx, |d, cx| d.set_tab(index, cx)))
                };
                let content = if self.tab == 1 {
                    self.history_list(&this, window, cx)
                } else {
                    let targets = self.store.read(cx).targets.clone();
                    if targets.is_empty() {
                        let add = this.clone();
                        dashed_note(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(12.))
                                .child(t("view.tools.screenshot_share.targets.empty", cx))
                                .child(
                                    Button::new(
                                        "ss-target-add-first",
                                        t("view.tools.screenshot_share.targets.add", cx),
                                    )
                                    .size(ButtonSize::Sm)
                                    .icon("plus")
                                    .on_click(
                                        move |_, window, cx| {
                                            add.update(cx, |d, cx| {
                                                let draft = new_draft(None, true, window, cx);
                                                d.open_draft(draft, cx);
                                            })
                                        },
                                    ),
                                ),
                            cx,
                        )
                        .into_any_element()
                    } else {
                        let add = this.clone();
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .children(
                                targets
                                    .iter()
                                    .map(|target| self.target_row(&this, target, cx)),
                            )
                            .child(
                                div().flex().child(
                                    Button::new(
                                        "ss-target-add",
                                        t("view.tools.screenshot_share.targets.add", cx),
                                    )
                                    .variant(ButtonVariant::Outline)
                                    .size(ButtonSize::Sm)
                                    .icon("plus")
                                    .on_click(
                                        move |_, window, cx| {
                                            add.update(cx, |d, cx| {
                                                let draft = new_draft(None, false, window, cx);
                                                d.open_draft(draft, cx);
                                            })
                                        },
                                    ),
                                ),
                            )
                            .into_any_element()
                    }
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(div().flex().child(tabs))
                    .child(content)
                    .into_any_element()
            }
        };

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header)
            .child(body)
    }
}
