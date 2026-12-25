//! `ScreenshotPrintDialog.tsx`: the framed-screenshot (print) options with
//! a live preview of the frame, then Save to folder (one or many) or Copy
//! (one).

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, img, prelude::*, AnyElement, App, Context, Entity, FontWeight, ImageSource, ObjectFit,
    RenderImage, ScrollHandle, SharedString, Subscription, Task, Window,
};
use gpui_component::input::{InputEvent, InputState};
use image::{Frame, RgbaImage};
use vrcx_0_core::screenshots::ScreenshotShareFacts;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::label;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::AnimatedImage;
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::page::{at_least, MD};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css_size, px};
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::caption::{PrintContent, PrintOptions, PrintPeople, PrintStyle};
use super::service::{self, print_text};
use super::state::{self, ShareStore};
use super::ui::{check_row, dialog_title, footer_band, scroll_area, width_5xl};
use crate::dialogs::host;
use crate::entity::actions::toast;
use crate::session::Session;

const DIALOG: &str = "screenshot-print";
/// `NOTE_MAX_LENGTH`, `PEOPLE_SEARCH_MIN` and `PREVIEW_DELAY_MS`.
const NOTE_MAX_LENGTH: usize = 60;
const PEOPLE_SEARCH_MIN: usize = 8;
const PREVIEW_DELAY: Duration = Duration::from_millis(150);
/// The right column (`17rem`) and the gap (`gap-5`).
const SIDE_WIDTH: f32 = 272.;
const SIDE_GAP: f32 = 20.;
const STYLES: [(PrintStyle, &str); 2] = [
    (PrintStyle::Modern, "modern"),
    (PrintStyle::Classic, "classic"),
];
const PEOPLE: [(PrintPeople, &str); 3] = [
    (PrintPeople::Count, "count"),
    (PrintPeople::Names, "names"),
    (PrintPeople::Off, "off"),
];

struct PrintDialog {
    session: Entity<Session>,
    store: Entity<ShareStore>,
    paths: Vec<String>,
    /// The edited options; `None` until one changes (then the saved ones
    /// show).
    options: Option<PrintOptions>,
    note: Entity<InputState>,
    search: Entity<InputState>,
    facts: Vec<ScreenshotShareFacts>,
    selected_people: Option<Vec<String>>,
    /// The caption preview, decoded, so that a new one replaces it at once.
    caption: Option<Arc<RenderImage>>,
    generation: u64,
    people_scroll: ScrollHandle,
    preview_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// Opens the dialog (`ScreenshotPrintDialog`) for `paths`.
pub fn open(session: &Entity<Session>, paths: Vec<String>, window: &mut Window, cx: &mut App) {
    let store = state::store(cx);
    let note = input_state(
        &t("view.tools.screenshot_print.note_placeholder", cx),
        "",
        window,
        cx,
    );
    let search = input_state(
        &t("view.tools.screenshot_print.people_search", cx),
        "",
        window,
        cx,
    );
    let dialog = cx.new(|cx| {
        let mut subscriptions = vec![cx.observe(&store, |d: &mut PrintDialog, _, cx| {
            if d.options.is_none() {
                d.schedule_preview(cx);
            }
            cx.notify();
        })];
        subscriptions.push(cx.subscribe_in(
            &note,
            window,
            |d, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value();
                    if value.chars().count() > NOTE_MAX_LENGTH {
                        let cut: String = value.chars().take(NOTE_MAX_LENGTH).collect();
                        input.update(cx, |state, cx| state.set_value(cut, window, cx));
                    }
                    d.schedule_preview(cx);
                    cx.notify();
                }
            },
        ));
        subscriptions.push(
            cx.subscribe_in(&search, window, |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        );
        PrintDialog {
            session: session.clone(),
            store: store.clone(),
            paths: paths.clone(),
            options: None,
            note,
            search,
            facts: Vec::new(),
            selected_people: None,
            caption: None,
            generation: 0,
            people_scroll: ScrollHandle::new(),
            preview_task: None,
            _subscriptions: subscriptions,
        }
    });
    // The window keeps a drawn image until told to drop it.
    dialog.update(cx, |_, cx| {
        cx.on_release(|d: &mut PrintDialog, cx| {
            if let Some(image) = d.caption.take() {
                cx.drop_image(image, None);
            }
        })
        .detach();
    });
    // `loadScreenshotPrintOptions`.
    let options = service::load_print_options(session, cx);
    let facts = service::load_facts(session, paths, cx);
    let weak = dialog.downgrade();
    cx.spawn(async move |cx| {
        if let Err(error) = options.await {
            tracing::warn!("Print options unavailable: {error}");
        }
        let _ = weak.update(cx, |d, cx| d.refresh(cx));
        match facts.await {
            Ok(facts) => {
                let _ = weak.update(cx, |d, cx| {
                    d.facts = facts;
                    d.refresh(cx);
                });
            }
            Err(error) => cx.update(|cx| toast(ToastKind::Error, error, cx)),
        }
    })
    .detach();
    let footer_dialog = dialog.clone();
    host::open(
        DIALOG,
        dialog,
        host::DialogSpec::popover(width_5xl).footer(move |_, cx| footer(&footer_dialog, cx)),
        window,
        cx,
    );
}

impl PrintDialog {
    fn current(&self, cx: &App) -> PrintOptions {
        self.options
            .unwrap_or_else(|| self.store.read(cx).print_options)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for fact in &self.facts {
            for person in &fact.people {
                if !names.contains(person) {
                    names.push(person.clone());
                }
            }
        }
        names
    }

    fn content(&self, cx: &App) -> PrintContent {
        PrintContent {
            note: self.note.read(cx).value().to_string(),
            people: self.selected_people.clone(),
        }
    }

    fn update_options(&mut self, patch: impl FnOnce(&mut PrintOptions), cx: &mut Context<Self>) {
        let mut next = self.current(cx);
        patch(&mut next);
        self.options = Some(next);
        self.refresh(cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.schedule_preview(cx);
        cx.notify();
    }

    /// The chosen people (`None`: everyone, so all of `names`).
    fn selected(&self, names: &[String]) -> Vec<String> {
        self.selected_people
            .clone()
            .unwrap_or_else(|| names.to_vec())
    }

    /// `PrintPreview`'s effect: the first screenshot's caption, drawn
    /// 150 ms after the last change.
    fn schedule_preview(&mut self, cx: &mut Context<Self>) {
        let Some(fact) = self.facts.first().cloned() else {
            return;
        };
        self.generation += 1;
        let generation = self.generation;
        let options = self.current(cx);
        let content = self.content(cx);
        let text = print_text(&fact, cx);
        self.preview_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREVIEW_DELAY).await;
            let still = this
                .update(cx, |d, _| d.generation == generation)
                .unwrap_or(false);
            if !still {
                return;
            }
            let rendered = cx
                .background_spawn(async move {
                    let image = super::raster::caption_image(&fact, &options, &content, &text);
                    preview_image(image)
                })
                .await;
            let _ = this.update(cx, |d, cx| {
                if d.generation != generation {
                    return;
                }
                if let Some(old) = d.caption.replace(rendered) {
                    cx.drop_image(old, None);
                }
                cx.notify();
            });
        }));
    }

    /// `PeoplePicker`'s `toggle`.
    fn toggle_person(&mut self, name: &str, checked: bool, cx: &mut Context<Self>) {
        let names = self.names();
        let selected = self.selected(&names);
        self.selected_people = Some(if checked {
            names
                .into_iter()
                .filter(|item| item == name || selected.contains(item))
                .collect()
        } else {
            selected.into_iter().filter(|item| item != name).collect()
        });
        self.refresh(cx);
    }
}

/// The caption as GPUI draws it (BGRA).
fn preview_image(mut image: RgbaImage) -> Arc<RenderImage> {
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(image)]))
}

fn field(title: SharedString, control: AnyElement, cx: &App) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(label(title, cx))
        .child(control)
}

/// `finish`: save the options, close, run the action.
fn finish(
    dialog: &Entity<PrintDialog>,
    window: &mut Window,
    cx: &mut App,
    action: impl FnOnce(&Entity<Session>, Vec<String>, PrintOptions, PrintContent, &mut App),
) {
    let (session, paths, options, content) = {
        let d = dialog.read(cx);
        (
            d.session.clone(),
            d.paths.clone(),
            d.current(cx),
            d.content(cx),
        )
    };
    service::save_print_options(&session, options, cx);
    host::close(DIALOG, window, cx);
    action(&session, paths, options, content, cx);
}

fn footer(dialog: &Entity<PrintDialog>, cx: &App) -> AnyElement {
    let (save, copy) = (dialog.clone(), dialog.clone());
    let single = dialog.read(cx).paths.len() == 1;
    let mut buttons = vec![
        Button::new("ss-print-save", t("view.tools.screenshot_print.save", cx))
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .icon("folder-down")
            .on_click(move |_, window, cx| {
                finish(&save, window, cx, |session, paths, options, content, cx| {
                    service::save_prints(session, paths, options, content, cx)
                })
            })
            .into_any_element(),
    ];
    if single {
        buttons.push(
            Button::new("ss-print-copy", t("view.tools.screenshot_print.copy", cx))
                .size(ButtonSize::Sm)
                .icon("copy")
                .on_click(move |_, window, cx| {
                    finish(
                        &copy,
                        window,
                        cx,
                        |session, mut paths, options, content, cx| {
                            if let Some(path) = paths.pop() {
                                service::copy_print(session, path, options, content, cx)
                            }
                        },
                    )
                })
                .into_any_element(),
        );
    }
    footer_band(buttons, cx)
}

impl PrintDialog {
    /// `PrintPreview`: the white print, the photo contained in its frame and
    /// the caption strip along the bottom.
    fn preview(&self, width: f32, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let height = width * 1440. / 2048.;
        let inner = width - 2.;
        let inner_height = height - 2.;
        let photo = self.facts.first().map(|fact| {
            div()
                .absolute()
                .top(px(inner_height * 0.0479))
                .left(px(inner * 0.03125))
                .w(px(inner * 0.9375))
                .h(px(inner_height * 0.75))
                .child(
                    AnimatedImage::new("ss-print-photo", fact.path.clone())
                        .fit(ObjectFit::Contain)
                        .size_hint(inner * 0.9375),
                )
        });
        let caption = self.caption.clone().map(|image| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(inner_height * 0.2021))
                .child(
                    img(ImageSource::Render(image))
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
        });
        div()
            .relative()
            .flex_none()
            .w(px(width))
            .h(px(height))
            .overflow_hidden()
            .rounded(px(6.))
            .border_1()
            .border_color(p.get("border"))
            .bg(gpui::white())
            .children(photo)
            .children(caption)
            .into_any_element()
    }

    /// `PeoplePicker`.
    fn people_picker(
        &self,
        this: &Entity<Self>,
        names: &[String],
        selected: &[String],
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let query = self.search.read(cx).value().trim().to_lowercase();
        let visible: Vec<&String> = if query.is_empty() {
            names.iter().collect()
        } else {
            names
                .iter()
                .filter(|name| name.to_lowercase().contains(&query))
                .collect()
        };
        let (all, none) = (this.clone(), this.clone());
        let all_names = names.to_vec();
        let header = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(t_with(
                        "view.tools.screenshot_print.people_selected",
                        &[
                            ("count", selected.len().to_string()),
                            ("total", names.len().to_string()),
                        ],
                        cx,
                    )),
            )
            .child(
                Button::new(
                    "ss-print-people-all",
                    t("view.tools.screenshot_print.people_all", cx),
                )
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Xs)
                .on_click(move |_, _, cx| {
                    let names = all_names.clone();
                    all.update(cx, |d, cx| {
                        d.selected_people = Some(names);
                        d.refresh(cx);
                    })
                }),
            )
            .child(
                Button::new(
                    "ss-print-people-none",
                    t("view.tools.screenshot_print.people_none", cx),
                )
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Xs)
                .on_click(move |_, _, cx| {
                    none.update(cx, |d, cx| {
                        d.selected_people = Some(Vec::new());
                        d.refresh(cx);
                    })
                }),
            );
        let rows = div().flex().flex_col().gap(px(6.)).pr(px(4.)).children(
            visible.into_iter().enumerate().map(|(index, name)| {
                let toggle = this.clone();
                let person = name.clone();
                check_row(
                    ("ss-print-person", index),
                    selected.contains(name),
                    false,
                    name.clone(),
                    Rc::new(move |checked, _, cx| {
                        toggle.update(cx, |d, cx| d.toggle_person(&person, checked, cx))
                    }),
                )
            }),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(8.))
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .child(header)
            .children((names.len() > PEOPLE_SEARCH_MIN).then(|| TextInput::new(&self.search)))
            .child(scroll_area(
                "screenshot-print-people",
                &self.people_scroll,
                192.,
                rows,
                window,
                cx,
            ))
            .child(
                div()
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(t("view.tools.screenshot_print.people_hint", cx)),
            )
            .into_any_element()
    }
}

impl Render for PrintDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let current = self.current(cx);
        let names = self.names();
        let wide = at_least(MD, window);
        let dialog_width = width_5xl(css_size(window.viewport_size()));
        let content_width = dialog_width - 32.;
        let preview_width = if wide {
            content_width - SIDE_WIDTH - SIDE_GAP
        } else {
            content_width
        };

        let style_labels: Vec<SharedString> = STYLES
            .iter()
            .map(|(_, key)| t(&format!("view.tools.screenshot_print.style_{key}"), cx))
            .collect();
        let style_select = {
            let this = this.clone();
            Select::new(
                "screenshot-print-style",
                style_labels,
                STYLES
                    .iter()
                    .position(|(style, _)| *style == current.style)
                    .unwrap_or(0),
                SIDE_WIDTH,
            )
            .on_change(move |index, _, cx| {
                if let Some((style, _)) = STYLES.get(index) {
                    let style = *style;
                    this.update(cx, |d, cx| d.update_options(|o| o.style = style, cx));
                }
            })
        };
        let people_labels: Vec<SharedString> = PEOPLE
            .iter()
            .map(|(_, key)| t(&format!("view.tools.screenshot_print.people_{key}"), cx))
            .collect();
        let people_select = {
            let this = this.clone();
            Select::new(
                "screenshot-print-people-mode",
                people_labels,
                PEOPLE
                    .iter()
                    .position(|(people, _)| *people == current.people)
                    .unwrap_or(0),
                SIDE_WIDTH,
            )
            .on_change(move |index, _, cx| {
                if let Some((people, _)) = PEOPLE.get(index) {
                    let people = *people;
                    this.update(cx, |d, cx| d.update_options(|o| o.people = people, cx));
                }
            })
        };
        let picker = (current.people == PrintPeople::Names && !names.is_empty()).then(|| {
            let selected = self.selected(&names);
            self.people_picker(&this, &names, &selected, window, cx)
        });
        let player_count = {
            let this = this.clone();
            check_row(
                "screenshot-print-player-count",
                current.player_count,
                false,
                t("view.tools.screenshot_print.player_count", cx),
                Rc::new(move |value, _, cx| {
                    this.update(cx, |d, cx| d.update_options(|o| o.player_count = value, cx))
                }),
            )
        };
        let stay = {
            let this = this;
            check_row(
                "screenshot-print-stay",
                current.stay,
                false,
                t("view.tools.screenshot_print.stay", cx),
                Rc::new(move |value, _, cx| {
                    this.update(cx, |d, cx| d.update_options(|o| o.stay = value, cx))
                }),
            )
        };
        let side = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(if wide { SIDE_WIDTH } else { content_width }))
            .gap(px(16.))
            .child(field(
                t("view.tools.screenshot_print.style", cx),
                style_select.into_any_element(),
                cx,
            ))
            .child(field(
                t("view.tools.screenshot_print.note", cx),
                TextInput::new(&self.note).into_any_element(),
                cx,
            ))
            .child(field(
                t("view.tools.screenshot_print.people", cx),
                people_select.into_any_element(),
                cx,
            ))
            .children(picker)
            .child(player_count)
            .child(stay);

        let title = if self.paths.len() > 1 {
            t_with(
                "view.tools.screenshot_print.dialog_title_many",
                &[("count", self.paths.len().to_string())],
                cx,
            )
        } else {
            t("view.tools.screenshot_print.dialog_title", cx)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(dialog_title(title).font_weight(FontWeight::MEDIUM))
            .child(
                div()
                    .flex()
                    .when(!wide, |el| el.flex_col())
                    .gap(px(SIDE_GAP))
                    .child(self.preview(preview_width, cx))
                    .child(side),
            )
    }
}
