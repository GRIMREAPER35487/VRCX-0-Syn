//! `ChatboxPagesCard`: the pages the status cycles through, each with its
//! lines (`ChatboxLineEditor`), reordered by dragging. Also
//! `usePresetSamples`: what each preset looks like with sample data.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Subscription, Window};
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant, Switch, SwitchSize};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::overlay::{hint_tooltip, DropdownMenu, MenuItem};
use vrcx_0_native_kit::page::on_search_commit;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::sortable::{
    DragHandle, SortableArea, SortableItem, SortableState, Strategy,
};
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::connection::parse_int;
use super::line_editor::{preset_menu, render_preset, LineEditor, Samples};
use super::model::{create_line, create_page, Limits, Page};
use super::presets::all_presets;
use super::ui::{settings_card, SettingsCardSpec, Synced};
use super::PageHandle;
use crate::session::Session;

/// `SecondsInput`'s blur: the entered number clamped to the limits, or the
/// stored value when it is not a number.
pub fn committed_seconds(text: &str, value: u32, limits: &Limits) -> u32 {
    match parse_int(text) {
        Some(parsed) => parsed
            .max(i64::from(limits.min_page_seconds))
            .min(i64::from(limits.max_page_seconds)) as u32,
        None => value,
    }
}

pub struct PagesCard {
    page: PageHandle,
    session: Entity<Session>,
    /// The card's own open state; `None` until it is clicked
    /// (`defaultOpen={config.statusEnabled}`).
    open: Option<bool>,
    pages_sortable: Entity<SortableState>,
    /// By page id.
    line_sortables: HashMap<String, Entity<SortableState>>,
    seconds: HashMap<String, (Synced, Subscription)>,
    /// By line id.
    editors: HashMap<String, Entity<LineEditor>>,
    samples: Samples,
    /// What the samples were asked for.
    samples_key: String,
}

impl PagesCard {
    pub fn new(
        page: PageHandle,
        session: Entity<Session>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let pages_sortable = {
            let page = page.clone();
            cx.new(|_| {
                SortableState::new(Strategy::VerticalList)
                    .distance(4.)
                    .on_drag_end(move |end, _, cx| {
                        let Some(over) = end.over.clone() else {
                            return;
                        };
                        // The items are keyed `page-<id>`.
                        let id = |key: &str| key.strip_prefix("page-").unwrap_or(key).to_string();
                        let (active, over) = (id(&end.active), id(&over));
                        let _ = page.update(cx, |page, cx| {
                            page.update_config(|config| config.move_page(&active, &over), cx)
                        });
                    })
            })
        };
        Self {
            page,
            session,
            open: None,
            pages_sortable,
            line_sortables: HashMap::new(),
            seconds: HashMap::new(),
            editors: HashMap::new(),
            samples: Rc::new(HashMap::new()),
            samples_key: String::new(),
        }
    }

    // ------------------------------------------------------------- Samples

    /// `usePresetSamples`: asks for the samples again when what they are
    /// made from changes.
    fn refresh_samples(&mut self, cx: &mut Context<Self>) {
        let Some(defaults) = self
            .page
            .read_with(cx, |page, _| page.meta().map(|m| m.default_formats))
            .ok()
            .flatten()
        else {
            return;
        };
        let inputs: Vec<serde_json::Value> = all_presets()
            .map(|preset| {
                serde_json::json!({
                    "template": render_preset(preset, cx),
                    "formats": defaults.with(&preset.formats),
                })
            })
            .collect();
        let Ok(key) = serde_json::to_string(&inputs) else {
            return;
        };
        if key == self.samples_key {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.samples_key = key.clone();
        cx.spawn(async move |this, cx| {
            let rendered = backend
                .call(move |h| {
                    let lines: Vec<_> =
                        serde_json::from_value(serde_json::Value::Array(inputs)).ok()?;
                    Some(h.chatbox().render_samples(&lines))
                })
                .await
                .flatten();
            let _ = this.update(cx, |this, cx| {
                // Only the newest request's answer counts.
                if this.samples_key != key {
                    return;
                }
                let Some(rendered) = rendered else {
                    return;
                };
                let samples = all_presets()
                    .enumerate()
                    .map(|(index, preset)| {
                        (
                            preset.id.to_string(),
                            rendered.get(index).cloned().unwrap_or_default(),
                        )
                    })
                    .collect();
                this.samples = Rc::new(samples);
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------- Updates

    fn update(&self, cx: &mut App, update: impl FnOnce(&mut super::model::Config)) {
        let _ = self
            .page
            .update(cx, |page, cx| page.update_config(update, cx));
    }

    fn commit_seconds(
        &mut self,
        page_id: &str,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((limits, stored)) = self
            .page
            .read_with(cx, |page, _| {
                let limits = page.meta()?.limits;
                let seconds = page
                    .config()?
                    .pages
                    .iter()
                    .find(|p| p.id == page_id)?
                    .seconds;
                Some((limits, seconds))
            })
            .ok()
            .flatten()
        else {
            return;
        };
        let seconds = committed_seconds(&value, stored, &limits);
        if let Some((field, _)) = self.seconds.get(page_id) {
            field.set(&seconds.to_string(), window, cx);
        }
        if seconds != stored {
            let id = page_id.to_string();
            self.update(cx, move |config| {
                config.update_page(&id, |page| page.seconds = seconds)
            });
        }
    }

    /// Keeps the per-page and per-line state in step with the config.
    fn prepare(&mut self, pages: &[Page], window: &mut Window, cx: &mut Context<Self>) {
        let page_ids: HashSet<&str> = pages.iter().map(|p| p.id.as_str()).collect();
        let line_ids: HashSet<&str> = pages
            .iter()
            .flat_map(|p| p.lines.iter().map(|l| l.id.as_str()))
            .collect();
        self.line_sortables
            .retain(|id, _| page_ids.contains(id.as_str()));
        self.seconds.retain(|id, _| page_ids.contains(id.as_str()));
        self.editors.retain(|id, _| line_ids.contains(id.as_str()));
        for page in pages {
            if !self.line_sortables.contains_key(&page.id) {
                let (handle, page_id) = (self.page.clone(), page.id.clone());
                let state = cx.new(|_| {
                    SortableState::new(Strategy::VerticalList)
                        .distance(4.)
                        .on_drag_end(move |end, _, cx| {
                            let Some(over) = end.over.clone() else {
                                return;
                            };
                            let (active, page_id) = (end.active.clone(), page_id.clone());
                            let _ = handle.update(cx, |page, cx| {
                                page.update_config(
                                    |config| config.move_line(&page_id, &active, &over),
                                    cx,
                                )
                            });
                        })
                });
                self.line_sortables.insert(page.id.clone(), state);
            }
            if !self.seconds.contains_key(&page.id) {
                let field = Synced::new("", &page.seconds.to_string(), window, cx);
                let id = page.id.clone();
                let sub = on_search_commit(
                    &field.input,
                    true,
                    window,
                    cx,
                    move |this, value, window, cx| this.commit_seconds(&id, value, window, cx),
                );
                self.seconds.insert(page.id.clone(), (field, sub));
            }
            for line in &page.lines {
                if !self.editors.contains_key(&line.id) {
                    let (handle, page_id, line) =
                        (self.page.clone(), page.id.clone(), line.clone());
                    let editor = cx.new(|cx| LineEditor::new(handle, page_id, &line, window, cx));
                    self.editors.insert(line.id.clone(), editor);
                }
            }
        }
    }

    // -------------------------------------------------------------- Layout

    #[allow(clippy::too_many_arguments)]
    fn page_row(
        &mut self,
        index: usize,
        page: &Page,
        active: bool,
        limits: &Limits,
        defaults: super::model::Formats,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let this = cx.entity();
        let page_id = page.id.clone();
        let handle = |id: SharedString, top: f32| {
            DragHandle::new(
                &if id.starts_with("page-") {
                    self.pages_sortable.clone()
                } else {
                    self.line_sortables[&page_id].clone()
                },
                id,
                div()
                    .flex_none()
                    .mt(px(top))
                    .child(icon("grip-vertical", 16., muted)),
            )
        };

        let (enabled_page, remove_page) = (this.clone(), this.clone());
        let enabled_id = page.id.clone();
        let remove_id = page.id.clone();
        let mut title = t_with(
            "view.tools.chatbox.pages.page",
            &[("index", (index + 1).to_string())],
            cx,
        )
        .to_string();
        if !page.enabled {
            title.push_str(&format!(
                " · {}",
                t("view.tools.chatbox.pages.page_off", cx)
            ));
        }
        let seconds_field = self.seconds.get_mut(&page.id).map(|(field, _)| {
            field.sync(&page.seconds.to_string(), window, cx);
            field.input.clone()
        });
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                Switch::new(
                    SharedString::from(format!("chatbox-page-on-{}", page.id)),
                    page.enabled,
                )
                .size(SwitchSize::Sm)
                .on_change(move |enabled, _, cx| {
                    let id = enabled_id.clone();
                    enabled_page.update(cx, |this, cx| {
                        this.update(cx, move |config| {
                            config.update_page(&id, |page| page.enabled = enabled)
                        });
                    });
                }),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .when(!page.enabled, |el| el.text_color(muted))
                    .child(title),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(muted)
                    .children(seconds_field.map(|input| {
                        TextInput::new(&input)
                            .width(64.)
                            .compact(28., text::SM, text::SM_LINE)
                    }))
                    .child(t("view.tools.chatbox.pages.seconds", cx)),
            )
            .child(hint_tooltip(
                SharedString::from(format!("chatbox-page-remove-tip-{}", page.id)),
                Button::new(
                    SharedString::from(format!("chatbox-page-remove-{}", page.id)),
                    "",
                )
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconSm)
                .icon("trash-2")
                .on_click(move |_, _, cx| {
                    let id = remove_id.clone();
                    remove_page.update(cx, |this, cx| {
                        this.update(cx, move |config| config.pages.retain(|p| p.id != id));
                        // The row's state goes with it on the next render.
                        cx.notify();
                    });
                }),
                t("view.tools.chatbox.pages.remove_page", cx),
            ));

        let line_ids: Vec<SharedString> = page
            .lines
            .iter()
            .map(|line| SharedString::from(line.id.clone()))
            .collect();
        let lines: AnyElement = if page.lines.is_empty() {
            div()
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .text_color(muted)
                .child(t("view.tools.chatbox.pages.empty_page", cx))
                .into_any_element()
        } else {
            let sortable = self.line_sortables[&page.id].clone();
            let rows = page.lines.iter().map(|line| {
                let remove = this.clone();
                let (remove_page_id, remove_line_id) = (page.id.clone(), line.id.clone());
                let editor = self.editors.get(&line.id).cloned();
                if let Some(editor) = &editor {
                    let samples = self.samples.clone();
                    editor.update(cx, |editor, _| editor.set_samples(&samples));
                }
                let row = div()
                    .flex()
                    .items_start()
                    .gap(px(4.))
                    .child(handle(SharedString::from(line.id.clone()), 11.))
                    .children(editor)
                    .child(
                        div().mt(px(5.)).child(hint_tooltip(
                            SharedString::from(format!("chatbox-line-remove-tip-{}", line.id)),
                            Button::new(
                                SharedString::from(format!("chatbox-line-remove-{}", line.id)),
                                "",
                            )
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconSm)
                            .icon("x")
                            .on_click(move |_, _, cx| {
                                let (page_id, line_id) =
                                    (remove_page_id.clone(), remove_line_id.clone());
                                remove.update(cx, |this, cx| {
                                    this.update(cx, move |config| {
                                        config.update_line(&page_id, &line_id, |_| None)
                                    });
                                    cx.notify();
                                });
                            }),
                            t("view.tools.chatbox.pages.remove_line", cx),
                        )),
                    );
                SortableItem::new(&sortable, SharedString::from(line.id.clone()), row)
            });
            SortableArea::new(&sortable, line_ids)
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(rows)
                .into_any_element()
        };

        let add_line = (page.lines.len() as u32) < limits.max_lines_per_page;
        let add_menu = add_line.then(|| {
            let blank = {
                let this = this.clone();
                let page_id = page.id.clone();
                MenuItem::new(t("view.tools.chatbox.pages.blank_line", cx)).on_select(
                    move |_, cx| {
                        let page_id = page_id.clone();
                        this.update(cx, |this, cx| {
                            this.update(cx, move |config| {
                                let line = create_line(&defaults, None, &|_| String::new());
                                config.update_page(&page_id, |page| page.lines.push(line));
                            });
                            cx.notify();
                        });
                    },
                )
            };
            let menu = DropdownMenu::new(
                SharedString::from(format!("chatbox-add-line-{}", page.id)),
                Button::new(
                    SharedString::from(format!("chatbox-add-line-button-{}", page.id)),
                    t("view.tools.chatbox.pages.add_line", cx),
                )
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Xs)
                .icon("plus"),
            )
            .align(vrcx_0_native_kit::overlay::Align::Start)
            .fit()
            .min_width(256.)
            .entry(blank)
            .separator();
            let (this, page_id) = (this.clone(), page.id.clone());
            let menu = preset_menu(
                menu,
                &self.samples,
                Rc::new(move |preset, _, cx| {
                    let page_id = page_id.clone();
                    let rendered = render_preset(preset, cx);
                    this.update(cx, |this, cx| {
                        this.update(cx, move |config| {
                            let line = create_line(&defaults, Some(preset), &|_| rendered.clone());
                            config.update_page(&page_id, |page| page.lines.push(line));
                        });
                        cx.notify();
                    });
                }),
                cx,
            );
            div().child(menu)
        });

        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(8.))
            .child(header)
            .child(lines)
            .children(add_menu);

        let border = if active {
            p.alpha("foreground", 30.)
        } else {
            p.get("border")
        };
        let row = div()
            .flex()
            .gap(px(8.))
            .p(px(8.))
            .rounded(radius_lg())
            .border_1()
            .border_color(border)
            .when(!page.enabled, |el| el.bg(p.alpha("muted", 30.)))
            .child(handle(SharedString::from(format!("page-{}", page.id)), 6.))
            .child(body);
        SortableItem::new(
            &self.pages_sortable,
            SharedString::from(format!("page-{}", page.id)),
            row,
        )
        .into_any_element()
    }
}

impl Render for PagesCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (config, meta, active_id) = {
            let Some(page) = self.page.upgrade() else {
                return div().into_any_element();
            };
            let page = page.read(cx);
            let (Some(config), Some(meta)) = (page.config(), page.meta()) else {
                return div().into_any_element();
            };
            (
                config.clone(),
                meta.clone(),
                page.status().and_then(|s| s.page_id.clone()),
            )
        };
        self.refresh_samples(cx);
        self.prepare(&config.pages, window, cx);
        let muted = theme(cx).palette().get("muted-foreground");
        let this = cx.entity();

        // `SortableItem`s are keyed `page-<id>` so a page and a line never
        // share an id.
        let ids: Vec<SharedString> = config
            .pages
            .iter()
            .map(|page| SharedString::from(format!("page-{}", page.id)))
            .collect();
        let rows: Vec<AnyElement> = config
            .pages
            .iter()
            .enumerate()
            .map(|(index, page)| {
                self.page_row(
                    index,
                    page,
                    active_id.as_deref() == Some(page.id.as_str()),
                    &meta.limits,
                    meta.default_formats,
                    window,
                    cx,
                )
            })
            .collect();

        let enabled = config.pages.iter().filter(|page| page.enabled).count();
        let description = if config.status_enabled {
            t_with(
                "view.tools.chatbox.pages.summary",
                &[
                    ("on", enabled.to_string()),
                    ("total", config.pages.len().to_string()),
                ],
                cx,
            )
        } else {
            t("view.tools.chatbox.module_off", cx)
        };
        let toggle = {
            let this = this.clone();
            Switch::new("chatbox-status-enabled", config.status_enabled).on_change(
                move |status_enabled, _, cx| {
                    this.update(cx, |this, cx| {
                        this.update(cx, move |config| config.status_enabled = status_enabled)
                    });
                },
            )
        };

        let mut body = div().flex().flex_col().gap(px(8.)).child(
            SortableArea::new(&self.pages_sortable, ids)
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(rows),
        );
        if (config.pages.len() as u32) < meta.limits.max_pages {
            let add = this.clone();
            body = body.child(
                div().child(
                    Button::new(
                        "chatbox-add-page",
                        t("view.tools.chatbox.pages.add_page", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon("plus")
                    .on_click(move |_, _, cx| {
                        add.update(cx, |this, cx| {
                            this.update(cx, |config| config.pages.push(create_page()));
                            cx.notify();
                        });
                    }),
                ),
            );
        }
        body = body.child(
            div()
                .text_size(px(text::XS))
                .line_height(px(text::XS_LINE))
                .text_color(muted)
                .child(t("view.tools.chatbox.pages.hint", cx)),
        );

        let open = self.open.unwrap_or(config.status_enabled);
        let toggle_card = this.clone();
        settings_card(
            SettingsCardSpec {
                id: "chatbox-status",
                open,
                title: t("view.tools.chatbox.pages.title", cx),
                description,
                action: Some(toggle.into_any_element()),
                on_toggle: Rc::new(move |open, _, cx| {
                    toggle_card.update(cx, |this, cx| {
                        this.open = Some(open);
                        cx.notify();
                    })
                }),
            },
            body,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        Limits {
            max_chars: 144,
            max_pages: 5,
            max_lines_per_page: 4,
            max_template_chars: 144,
            max_decimals: 3,
            max_afk_text_chars: 64,
            max_quick_phrases: 10,
            min_page_seconds: 3,
            max_page_seconds: 60,
        }
    }

    #[test]
    fn seconds_are_clamped_to_the_limits() {
        assert_eq!(committed_seconds("10", 8, &limits()), 10);
        assert_eq!(committed_seconds("1", 8, &limits()), 3);
        assert_eq!(committed_seconds("999", 8, &limits()), 60);
        assert_eq!(committed_seconds("12abc", 8, &limits()), 12);
    }

    #[test]
    fn seconds_that_are_not_a_number_keep_the_stored_value() {
        assert_eq!(committed_seconds("", 8, &limits()), 8);
        assert_eq!(committed_seconds("abc", 8, &limits()), 8);
    }

    #[test]
    fn a_new_line_has_a_fresh_id() {
        let a = create_line(&Default::default(), None, &|_| String::new());
        let b = create_line(&Default::default(), None, &|_| String::new());
        assert_ne!(a.id, b.id);
    }
}
