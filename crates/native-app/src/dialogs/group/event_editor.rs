//! `GroupEventEditorDialog` with `useGroupEventEditor`: the event create
//! and edit dialog over [`super::event_form`]. Saving calls
//! `createGroupEvent` / `updateGroupEvent`, Delete asks first and calls
//! `deleteGroupEvent`; each only on its click. The web `datetime-local`
//! inputs are [`DateTimeInput`]s: a field in `YYYY-MM-DDTHH:MM` (local
//! time) with a calendar and time picker.

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Window};
use gpui_component::input::{InputState, TextareaState};
use serde_json::Value;
use vrcx_0_contracts::vrchat_requests::GroupCalendarEventAccessType;
use vrcx_0_native_kit::chips_combobox::{ChipItem, ChipsCombobox, ChipsComboboxState};
use vrcx_0_native_kit::components::{
    Button, ButtonSize, ButtonVariant, Checkbox, ToggleGroup, ToggleGroupVariant,
};
use vrcx_0_native_kit::date_time_input::DateTimeInput;
use vrcx_0_native_kit::dates::{now_ms, system_time_zone};
use vrcx_0_native_kit::forms::{field, field_description, field_error, field_row, label};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, text_area, textarea_state, TextInput};
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::overlay::Select;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::event_form::*;
use super::gallery_field::GalleryField;
use super::limits::{input_max_length, textarea_max_length};
use super::{response_json, s, GroupDialog};
use crate::dialogs::chrome::{band, width_2xl};
use crate::entity::actions::toast;
use crate::entity::format::js_number_text;
use crate::entity::modal::{confirm, Confirm};
use crate::session::Session;

const DIALOG_ID: &str = "group-event-editor";
const I18N: &str = "dialog.group_event_edit";

const WEEKDAY_KEYS: [&str; 7] = [
    "common.days.monday",
    "common.days.tuesday",
    "common.days.wednesday",
    "common.days.thursday",
    "common.days.friday",
    "common.days.saturday",
    "common.days.sunday",
];
const REPEATS: [Repeat; 4] = [
    Repeat::None,
    Repeat::Weekly,
    Repeat::Monthly,
    Repeat::Yearly,
];
const PATTERNS: [WeeklyPattern; 4] = [
    WeeklyPattern::EveryWeek,
    WeeklyPattern::Weekdays,
    WeeklyPattern::Weekend,
    WeeklyPattern::Custom,
];
const ENDS: [RepeatEnd; 3] = [
    RepeatEnd::Never,
    RepeatEnd::AfterOccurrences,
    RepeatEnd::AfterDate,
];

/// `openCreate`.
pub(super) fn open_create(group: &Entity<GroupDialog>, window: &mut Window, cx: &mut App) {
    open(group, create_group_event_form(now_ms()), window, cx);
}

/// `openEdit(event)`.
pub(super) fn open_edit(
    group: &Entity<GroupDialog>,
    event: &Value,
    window: &mut Window,
    cx: &mut App,
) {
    open(group, group_event_form_from_event(event), window, cx);
}

fn open(group: &Entity<GroupDialog>, form: GroupEventForm, window: &mut Window, cx: &mut App) {
    let group = group.clone();
    let state = cx.new(|cx| EventEditor::new(group, form, window, cx));
    let footer_state = state.clone();
    super::super::host::open(
        DIALOG_ID,
        state,
        super::super::host::DialogSpec::popover(width_2xl)
            .footer(move |_, cx| footer(&footer_state, cx)),
        window,
        cx,
    );
}

/// `remove(eventId, title)`: confirms, then deletes. `editor` is set when
/// the editor dialog is open (it shows the busy state and closes).
pub(super) fn delete_event(
    group: &Entity<GroupDialog>,
    event_id: String,
    title: String,
    editor: Option<Entity<EventEditor>>,
    window: &mut Window,
    cx: &mut App,
) {
    if event_id.is_empty() {
        return;
    }
    let options = Confirm {
        details: String::new(),
        title: t(&format!("{I18N}.delete_confirm"), cx).to_string(),
        description: title,
        confirm_text: t("common.actions.delete", cx).to_string(),
        cancel_text: t("common.actions.cancel", cx).to_string(),
        destructive: true,
    };
    let group = group.clone();
    confirm(
        options,
        move |ok, _, cx| {
            if !ok {
                return;
            }
            if let Some(editor) = &editor {
                editor.update(cx, |e, cx| e.set_saving(true, cx));
            }
            let (backend, group_id) = {
                let g = group.read(cx);
                (g.session.read(cx).backend.clone(), g.group_id.clone())
            };
            let Some(backend) = backend else { return };
            cx.spawn(async move |cx| {
                let result = backend
                    .call_async(move |h| async move {
                        let response = h
                            .vrchat_remote()
                            .delete_group_event(group_id, event_id)
                            .await
                            .map_err(|e| e.to_string())?;
                        response_json(&response, "VRChat tool request failed").map(|_| ())
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new()));
                cx.update(|cx| {
                    if let Some(editor) = &editor {
                        editor.update(cx, |e, cx| e.set_saving(false, cx));
                    }
                    match result {
                        Ok(()) => {
                            let title = t(&format!("{I18N}.delete_success"), cx);
                            toast(ToastKind::Success, title, cx);
                            if editor.is_some() {
                                close_editor(cx);
                            }
                            group.update(cx, |d, cx| {
                                d.announce(cx);
                                d.load_events(cx);
                            });
                        }
                        Err(message) => {
                            let fallback = t(&format!("{I18N}.delete_error"), cx);
                            toast(ToastKind::Error, user_facing_error(&message, &fallback), cx);
                        }
                    }
                });
            })
            .detach();
        },
        window,
        cx,
    );
}

/// Closes the editor from a task.
fn close_editor(cx: &mut App) {
    crate::dialogs::system::with_window(cx, |window, cx| {
        super::super::host::close(DIALOG_ID, window, cx)
    });
}

pub(super) struct EventEditor {
    group: Entity<GroupDialog>,
    session: Entity<Session>,
    form: GroupEventForm,
    title: Entity<InputState>,
    description: Entity<TextareaState>,
    starts_at: Entity<InputState>,
    ends_at: Entity<InputState>,
    interval: Entity<InputState>,
    occurrences: Entity<InputState>,
    end_date: Entity<InputState>,
    tags: Entity<InputState>,
    host_early: Entity<InputState>,
    guest_early: Entity<InputState>,
    close_after: Entity<InputState>,
    languages: Entity<ChipsComboboxState>,
    gallery: Entity<GalleryField>,
    group_name: String,
    private: bool,
    roles: Vec<(String, String)>,
    pub saving: bool,
}

/// `languageKeys` (`fallbackLanguageOptions`).
const LANGUAGE_KEYS: &[&str] = &[
    "eng", "kor", "rus", "spa", "por", "zho", "deu", "jpn", "fra", "swe", "nld", "pol", "dan",
    "nor", "ita", "tha", "fin", "hun", "ces", "tur", "ara", "ron", "vie", "ukr", "ase", "bfi",
    "dse", "fsl", "jsl", "kvk", "mlt", "ind", "hrv", "heb", "afr", "ben", "bul", "cmn", "cym",
    "ell", "est", "fil", "gla", "gle", "hin", "hmn", "hye", "isl", "lav", "lit", "ltz", "mar",
    "mkd", "msa", "sco", "slk", "slv", "tel", "mri", "wuu", "yue", "tws", "asf", "nzs", "gsg",
];

impl EventEditor {
    fn new(
        group: Entity<GroupDialog>,
        form: GroupEventForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = group.read(cx).session.clone();
        let (group_name, private, roles) = {
            let g = group.read(cx).group.clone();
            let g = g.as_ref();
            let roles: Vec<(String, String)> = g
                .and_then(|g| g.get("roles"))
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .filter_map(|r| {
                            let id = s(Some(r), "id");
                            if id.is_empty() {
                                return None;
                            }
                            let name = s(Some(r), "name");
                            let name = if name.is_empty() { id } else { name };
                            Some((id.to_string(), name.to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default();
            (
                s(g, "name").to_string(),
                s(g, "privacy") == "private",
                roles,
            )
        };
        let fmt = "YYYY-MM-DDTHH:MM";
        let text_field =
            |placeholder: &str, value: &str, window: &mut Window, cx: &mut Context<Self>| {
                let state = input_state(placeholder, value, window, cx);
                cx.observe(&state, |_, _, cx| cx.notify()).detach();
                state
            };
        let title = text_field("", &form.title, window, cx);
        let starts_at = text_field(fmt, &form.starts_at, window, cx);
        let ends_at = text_field(fmt, &form.ends_at, window, cx);
        let interval = text_field("", &form.interval.to_string(), window, cx);
        let occurrences = text_field("", &form.occurrence_count.to_string(), window, cx);
        let end_date = text_field(fmt, &form.repeat_end_date, window, cx);
        let tags = text_field("", &form.tags, window, cx);
        let host_early = text_field("", &form.host_early_join_minutes.to_string(), window, cx);
        let guest_early = text_field("", &form.guest_early_join_minutes.to_string(), window, cx);
        let close_after = text_field(
            "",
            &form.close_instance_after_end_minutes.to_string(),
            window,
            cx,
        );
        let description = textarea_state("", window, cx);
        description.update(cx, |s, cx| {
            s.set_value(form.description.clone(), window, cx)
        });
        cx.observe(&description, |_, _, cx| cx.notify()).detach();
        input_max_length(&title, GROUP_EVENT_TITLE_MAX, window, cx).detach();
        textarea_max_length(&description, GROUP_EVENT_DESCRIPTION_MAX, window, cx).detach();

        // `useSpokenLanguageSelection`: the options, then chosen keys the
        // options lack (as `KEY`).
        let mut options: Vec<(String, String)> = LANGUAGE_KEYS
            .iter()
            .map(|k| (k.to_string(), crate::entity::instance::language_name(k, cx)))
            .collect();
        options.sort_by_key(|(_, name)| name.to_lowercase());
        let mut items: Vec<ChipItem> = form
            .languages
            .iter()
            .filter(|k| !options.iter().any(|(o, _)| o == *k))
            .map(|k| ChipItem::new(k.clone(), k.to_uppercase()))
            .collect();
        items.extend(
            options.iter().map(|(k, name)| {
                ChipItem::new(k.clone(), format!("{name} ({})", k.to_uppercase()))
            }),
        );
        let selected: Vec<SharedString> = form
            .languages
            .iter()
            .take(GROUP_EVENT_LANGUAGE_LIMIT)
            .cloned()
            .map(Into::into)
            .collect();
        let placeholder = t("dialog.user.label.languages", cx);
        let languages =
            cx.new(|cx| ChipsComboboxState::new(&placeholder, items, selected, window, cx));
        cx.observe(&languages, |_, _, cx| cx.notify()).detach();
        // `PROFILE_LIST_LIMIT`: a pick past the limit is taken back.
        let picker = languages.downgrade();
        languages.update(cx, |state, _| {
            state.on_change(move |mut selected, window, cx| {
                if selected.len() <= GROUP_EVENT_LANGUAGE_LIMIT {
                    return;
                }
                selected.truncate(GROUP_EVENT_LANGUAGE_LIMIT);
                let _ = picker.update(cx, |state, cx| state.set_selected(selected, window, cx));
            })
        });
        let gallery = {
            let session = session.clone();
            let image = form.image_id.clone();
            cx.new(|cx| GalleryField::new("group-event-image", session, &image, window, cx))
        };
        cx.observe(&gallery, |_, _, cx| cx.notify()).detach();
        let mut form = form;
        if private {
            form.access_type = GroupCalendarEventAccessType::Group;
        }
        Self {
            group,
            session,
            form,
            title,
            description,
            starts_at,
            ends_at,
            interval,
            occurrences,
            end_date,
            tags,
            host_early,
            guest_early,
            close_after,
            languages,
            gallery,
            group_name,
            private,
            roles,
            saving: false,
        }
    }

    /// The form with the text fields' current values.
    fn current(&self, cx: &App) -> GroupEventForm {
        let value = |s: &Entity<InputState>| s.read(cx).value().to_string();
        let mut form = self.form.clone();
        form.title = value(&self.title)
            .chars()
            .take(GROUP_EVENT_TITLE_MAX)
            .collect();
        form.description = self
            .description
            .read(cx)
            .value()
            .chars()
            .take(GROUP_EVENT_DESCRIPTION_MAX)
            .collect();
        form.starts_at = value(&self.starts_at);
        form.ends_at = value(&self.ends_at);
        form.interval = js_number_text(&value(&self.interval));
        form.occurrence_count = js_number_text(&value(&self.occurrences));
        form.repeat_end_date = value(&self.end_date);
        form.tags = value(&self.tags);
        form.host_early_join_minutes = js_number_text(&value(&self.host_early));
        form.guest_early_join_minutes = js_number_text(&value(&self.guest_early));
        form.close_instance_after_end_minutes = js_number_text(&value(&self.close_after));
        form.languages = self
            .languages
            .read(cx)
            .selected()
            .iter()
            .map(|v| v.to_string())
            .collect();
        form.image_id = self.gallery.read(cx).image_id(cx);
        form
    }

    fn errors(&self, cx: &App) -> Vec<FormError> {
        group_event_form_errors(&self.current(cx), now_ms())
    }

    /// `submit`.
    fn submit(&mut self, cx: &mut Context<Self>) {
        let form = self.current(cx);
        if self.saving || !group_event_form_errors(&form, now_ms()).is_empty() {
            return;
        }
        let (backend, group_id) = {
            let g = self.group.read(cx);
            (self.session.read(cx).backend.clone(), g.group_id.clone())
        };
        let Some(backend) = backend else { return };
        let mutation = match group_event_mutation(&form, &system_time_zone()) {
            Ok(m) => m,
            Err(message) => {
                let fallback = t(&format!("{I18N}.save_error"), cx);
                toast(ToastKind::Error, user_facing_error(&message, &fallback), cx);
                return;
            }
        };
        self.set_saving(true, cx);
        // Held here so the result is handled even if the editor is gone.
        let group = self.group.clone();
        let edit = form.mode == Mode::Edit;
        let event_id = form.event_id;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call_async(move |h| async move {
                    let response = if edit {
                        h.vrchat_remote()
                            .update_group_event(group_id, event_id, mutation)
                            .await
                    } else {
                        h.vrchat_remote()
                            .create_group_event(group_id, mutation)
                            .await
                    }
                    .map_err(|e| e.to_string())?;
                    response_json(&response, "VRChat tool request failed").map(|_| ())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            let editor = this.update(cx, |d, cx| d.set_saving(false, cx));
            cx.update(|cx| match result {
                Ok(()) => {
                    let key = if edit {
                        "edit_success"
                    } else {
                        "create_success"
                    };
                    toast(ToastKind::Success, t(&format!("{I18N}.{key}"), cx), cx);
                    if editor.is_ok() {
                        close_editor(cx);
                    }
                    group.update(cx, |g, cx| {
                        g.announce(cx);
                        g.load_events(cx);
                    });
                }
                Err(message) => {
                    let fallback = t(&format!("{I18N}.save_error"), cx);
                    toast(ToastKind::Error, user_facing_error(&message, &fallback), cx);
                }
            });
        })
        .detach();
    }

    /// The editor cannot be closed while a request is out.
    fn set_saving(&mut self, saving: bool, cx: &mut Context<Self>) {
        self.saving = saving;
        super::super::host::set_busy(DIALOG_ID, saving, cx);
        cx.notify();
    }

    fn patch(&mut self, f: impl FnOnce(&mut GroupEventForm), cx: &mut Context<Self>) {
        f(&mut self.form);
        cx.notify();
    }
}

fn toggled(values: &[String], value: &str, checked: bool) -> Vec<String> {
    let mut out: Vec<String> = values.iter().filter(|v| *v != value).cloned().collect();
    if checked {
        out.push(value.to_string());
    }
    out
}

/// A label with its `n/max` counter.
fn counted(name: gpui::Div, count: String, cx: &App) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(name)
        .child(
            div()
                .text_size(px(text::XS))
                .text_color(theme(cx).palette().get("muted-foreground"))
                .child(count),
        )
}

impl Render for EventEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let form = self.current(cx);
        let errors = group_event_form_errors(&form, now_ms());
        let saving = self.saving;
        let is_edit = form.mode == Mode::Edit;
        let tr = |key: &str, cx: &App| t(&format!("{I18N}.{key}"), cx);
        let half = || div().flex_1().min_w(px(0.));
        let pair = |a: AnyElement, b: AnyElement| {
            div()
                .flex()
                .gap(px(16.))
                .child(half().child(a))
                .child(half().child(b))
        };
        type Patch = Box<dyn Fn(usize, &mut GroupEventForm)>;
        let select = |id: &'static str, options: Vec<SharedString>, selected: usize, on: Patch| {
            let this = this.clone();
            Select::new(id, options, selected, 300.)
                .on_change(move |i, _, cx| this.update(cx, |e, cx| e.patch(|f| on(i, f), cx)))
        };

        let title_field = field()
            .child(counted(
                label(tr("title", cx), cx),
                format!("{}/{GROUP_EVENT_TITLE_MAX}", form.title.chars().count()),
                cx,
            ))
            .child(TextInput::new(&self.title).disabled(saving));
        let description_field = field()
            .child(counted(
                label(tr("description", cx), cx),
                format!(
                    "{}/{GROUP_EVENT_DESCRIPTION_MAX}",
                    form.description.chars().count()
                ),
                cx,
            ))
            .child(text_area(&self.description, window, cx));
        let week_start = self.session.read(cx).week_start();
        let start_bad = errors.contains(&FormError::StartInPast);
        let range_bad = errors.contains(&FormError::DateRange);
        let dates = pair(
            field()
                .child(label(tr("starts_at", cx), cx))
                .child(
                    DateTimeInput::new("group-event-starts-at", &self.starts_at)
                        .week_start(week_start)
                        .disabled(saving)
                        .invalid(start_bad),
                )
                .when(start_bad, |el| {
                    el.child(field_error(tr("start_in_past", cx), cx))
                })
                .into_any_element(),
            field()
                .child(label(tr("ends_at", cx), cx))
                .child(
                    DateTimeInput::new("group-event-ends-at", &self.ends_at)
                        .week_start(week_start)
                        .disabled(saving)
                        .invalid(range_bad),
                )
                .when(range_bad, |el| {
                    el.child(field_error(tr("invalid_date_range", cx), cx))
                })
                .into_any_element(),
        );

        // The recurrence block (not for a series occurrence).
        let mut repeat_block = div().flex().flex_col().gap(px(16.));
        if !form.is_series_occurrence {
            let repeat_labels: Vec<SharedString> = REPEATS
                .iter()
                .map(|r| tr(&format!("repeat_values.{}", r.key()), cx))
                .collect();
            let repeat_field = field()
                .child(label(tr("repeat", cx), cx))
                .child(select(
                    "group-event-repeat",
                    repeat_labels,
                    REPEATS.iter().position(|r| *r == form.repeat).unwrap_or(0),
                    Box::new(|i, f| f.repeat = REPEATS[i]),
                ))
                .into_any_element();
            let second = if form.repeat != Repeat::None {
                field()
                    .child(label(tr("repeat_every", cx), cx))
                    .child(TextInput::new(&self.interval).disabled(saving))
                    .into_any_element()
            } else {
                div().into_any_element()
            };
            repeat_block = repeat_block.child(pair(repeat_field, second));
            if form.repeat == Repeat::Weekly {
                let labels: Vec<SharedString> = PATTERNS
                    .iter()
                    .map(|r| tr(&format!("weekly_pattern_values.{}", r.key()), cx))
                    .collect();
                let mut weekly = field()
                    .child(label(tr("weekly_pattern", cx), cx))
                    .child(select(
                        "group-event-pattern",
                        labels,
                        PATTERNS
                            .iter()
                            .position(|r| *r == form.weekly_pattern)
                            .unwrap_or(0),
                        Box::new(|i, f| f.weekly_pattern = PATTERNS[i]),
                    ));
                if form.weekly_pattern == WeeklyPattern::Custom {
                    let days: Vec<SharedString> = WEEKDAY_KEYS.iter().map(|k| t(k, cx)).collect();
                    let selected: Vec<usize> = GROUP_EVENT_WEEKDAYS
                        .iter()
                        .enumerate()
                        .filter(|(_, d)| form.custom_days.iter().any(|c| c == *d))
                        .map(|(i, _)| i)
                        .collect();
                    let this = this.clone();
                    let current = form.custom_days.clone();
                    weekly = weekly.child(
                        ToggleGroup::new("group-event-days", days)
                            .variant(ToggleGroupVariant::Outline)
                            .separators()
                            .selected_many(selected)
                            .on_select(move |i, _, cx| {
                                let day = GROUP_EVENT_WEEKDAYS[i];
                                let on = !current.iter().any(|d| d == day);
                                let next = toggled(&current, day, on);
                                this.update(cx, |e, cx| e.patch(|f| f.custom_days = next, cx))
                            }),
                    );
                }
                repeat_block = repeat_block.child(weekly);
            }
            if form.repeat != Repeat::None {
                let labels: Vec<SharedString> = ENDS
                    .iter()
                    .map(|r| tr(&format!("ends_values.{}", r.key()), cx))
                    .collect();
                let ends = field()
                    .child(label(tr("ends", cx), cx))
                    .child(select(
                        "group-event-ends",
                        labels,
                        ENDS.iter().position(|r| *r == form.repeat_end).unwrap_or(0),
                        Box::new(|i, f| f.repeat_end = ENDS[i]),
                    ))
                    .into_any_element();
                let extra = match form.repeat_end {
                    RepeatEnd::AfterOccurrences => field()
                        .child(label(tr("occurrence_count", cx), cx))
                        .child(TextInput::new(&self.occurrences).disabled(saving))
                        .into_any_element(),
                    RepeatEnd::AfterDate => field()
                        .child(label(tr("end_date", cx), cx))
                        .child(
                            DateTimeInput::new("group-event-repeat-end", &self.end_date)
                                .week_start(week_start)
                                .disabled(saving),
                        )
                        .into_any_element(),
                    RepeatEnd::Never => div().into_any_element(),
                };
                repeat_block = repeat_block.child(pair(ends, extra));
            }
        }

        // Access type and category.
        let access = {
            let this = this.clone();
            ToggleGroup::new(
                "group-event-access",
                [tr("access_group", cx), tr("access_public", cx)],
            )
            .variant(ToggleGroupVariant::Outline)
            .separators()
            .selected(Some(usize::from(
                form.access_type == GroupCalendarEventAccessType::Public,
            )))
            .disabled_items([saving || self.private; 2])
            .on_select(move |i, _, cx| {
                this.update(cx, |e, cx| {
                    e.patch(
                        |f| {
                            f.access_type = if i == 1 {
                                GroupCalendarEventAccessType::Public
                            } else {
                                GroupCalendarEventAccessType::Group
                            }
                        },
                        cx,
                    )
                })
            })
        };
        let category_labels: Vec<SharedString> = GROUP_EVENT_CATEGORIES
            .iter()
            .map(|c| tr(&format!("categories.{c}"), cx))
            .collect();
        let access_category = pair(
            field()
                .child(label(tr("access_type", cx), cx))
                .child(access)
                .into_any_element(),
            field()
                .child(label(tr("category", cx), cx))
                .child(select(
                    "group-event-category",
                    category_labels,
                    GROUP_EVENT_CATEGORIES
                        .iter()
                        .position(|c| *c == form.category)
                        .unwrap_or(0),
                    Box::new(|i, f| f.category = GROUP_EVENT_CATEGORIES[i].to_string()),
                ))
                .into_any_element(),
        );
        let tags_field = field()
            .child(label(tr("tags", cx), cx))
            .child(TextInput::new(&self.tags).disabled(saving))
            .child(field_description(tr("tags_help", cx), cx));
        let languages_field = field()
            .child(label(t("dialog.user.label.languages", cx), cx))
            .child(ChipsCombobox::new("group-event-languages", &self.languages));

        type Toggle = Box<dyn Fn(bool, &mut GroupEventForm)>;
        let (smooth_scroll, smooth_glide) =
            vrcx_0_native_kit::smooth_scroll::smooth_parts("group-event-roles", window, cx);
        let check = |id: String, checked: bool, name: SharedString, on: Toggle| {
            let this = this.clone();
            field_row()
                .w_auto()
                .child(Checkbox::new(id, checked).disabled(saving).on_change(
                    move |value, _, cx| this.update(cx, |e, cx| e.patch(|f| on(value, f), cx)),
                ))
                .child(label(name, cx))
        };
        let platforms = field().child(label(tr("platforms", cx), cx)).child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(16.))
                .children(GROUP_EVENT_PLATFORMS.iter().map(|platform| {
                    let platform = *platform;
                    let current = form.platforms.clone();
                    check(
                        format!("group-event-platform-{platform}"),
                        form.platforms.iter().any(|p| p == platform),
                        tr(&format!("platform_values.{platform}"), cx),
                        Box::new(move |on, f| f.platforms = toggled(&current, platform, on)),
                    )
                })),
        );
        let roles = (!self.roles.is_empty()).then(|| {
            field()
                .child(label(tr("roles", cx), cx))
                .child(field_description(tr("roles_help", cx), cx))
                .child(
                    div()
                        .id("group-event-roles")
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .max_h(px(192.))
                        .overflow_y_scroll()
                        .track_scroll(&smooth_scroll)
                        .child(smooth_glide)
                        .p(px(8.))
                        .rounded(radius_md())
                        .border_1()
                        .border_color(p.get("border"))
                        .children(self.roles.iter().map(|(id, name)| {
                            let current = form.role_ids.clone();
                            let role = id.clone();
                            div().w(px(280.)).min_w(px(0.)).child(check(
                                format!("group-event-role-{id}"),
                                form.role_ids.contains(id),
                                name.clone().into(),
                                Box::new(move |on, f| f.role_ids = toggled(&current, &role, on)),
                            ))
                        })),
                )
        });
        let minutes = {
            let invalid = errors.contains(&FormError::Minutes);
            let one = |key: &str, state: &Entity<InputState>, cx: &App| {
                half().child(
                    field().child(label(tr(key, cx), cx)).child(
                        TextInput::new(state)
                            .disabled(saving || is_edit)
                            .invalid(invalid),
                    ),
                )
            };
            div()
                .flex()
                .gap(px(16.))
                .child(one("host_early_join", &self.host_early, cx))
                .child(one("guest_early_join", &self.guest_early, cx))
                .child(one("close_after_end", &self.close_after, cx))
        };
        let notify = (!is_edit).then(|| {
            check(
                "group-event-send-notification".into(),
                form.send_creation_notification,
                tr("send_notification", cx),
                Box::new(|on, f| f.send_creation_notification = on),
            )
        });

        let max_h = (css(window.viewport_size().height) - 220.).max(200.);
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::BASE))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(tr(
                                if is_edit {
                                    "edit_header"
                                } else {
                                    "create_header"
                                },
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .text_color(p.get("muted-foreground"))
                            .child(self.group_name.clone()),
                    ),
            )
            .child(
                div()
                    .id("group-event-editor-body")
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .max_h(px(max_h))
                    .smooth_scroll_y(window, cx)
                    .px(px(4.))
                    .pb(px(12.))
                    .child(title_field)
                    .child(description_field)
                    .child(dates)
                    .child(repeat_block)
                    .child(access_category)
                    .child(tags_field)
                    .child(languages_field)
                    .child(platforms)
                    .children(roles)
                    .child(self.gallery.clone())
                    .child(minutes)
                    .children(notify),
            )
    }
}

/// `DialogFooter`: Delete (edit only), Cancel and Save / Create.
fn footer(state: &Entity<EventEditor>, cx: &App) -> AnyElement {
    let e = state.read(cx);
    let (saving, is_edit) = (e.saving, e.form.mode == Mode::Edit);
    let invalid = !e.errors(cx).is_empty();
    let (submit, delete) = (state.clone(), state.clone());
    let mut row = band(cx).justify_end();
    if is_edit {
        row = row.child(
            div().mr_auto().child(
                Button::new("group-event-delete", t(&format!("{I18N}.delete"), cx))
                    .variant(ButtonVariant::Destructive)
                    .size(ButtonSize::Sm)
                    .icon("trash-2")
                    .disabled(saving)
                    .on_click(move |_, window, cx| {
                        let (group, id, title) = {
                            let e = delete.read(cx);
                            (
                                e.group.clone(),
                                e.form.event_id.clone(),
                                e.current(cx).title,
                            )
                        };
                        delete_event(&group, id, title, Some(delete.clone()), window, cx)
                    }),
            ),
        );
    }
    row.child(
        Button::new("group-event-cancel", t("common.actions.cancel", cx))
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .disabled(saving)
            .on_click(|_, window, cx| super::super::host::close(DIALOG_ID, window, cx)),
    )
    .child(
        Button::new(
            "group-event-save",
            t(
                &format!("{I18N}.{}", if is_edit { "save" } else { "create" }),
                cx,
            ),
        )
        .size(ButtonSize::Sm)
        .disabled(saving || invalid)
        .on_click(move |_, _, cx| submit.update(cx, |e, cx| e.submit(cx))),
    )
    .into_any_element()
}
