//! The page's toolbar: the user picker, the Search / Day tabs,
//! `InstanceActivityDateControls`, the search with its date range, the
//! refresh button and the sort menu (`ToolbarViewMenu`).

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{div, prelude::*, AnyElement, App, Context, SharedString, Window};
use vrcx_0_contracts::social_aggregates::ResolvedUserRow;
use vrcx_0_native_kit::calendar::{Calendar, Selection};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Switch};
use vrcx_0_native_kit::date_time_range::{DateTimeRangePicker, DateTimeRangeValue, PickerLabels};
use vrcx_0_native_kit::dates::{
    format_compact_date_time, format_date_filter, format_date_label, DateFilter, DatePrefs,
};
use vrcx_0_native_kit::forms::label;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, Popover, Select};
use vrcx_0_native_kit::page::{
    page_toolbar, page_toolbar_row, search_date_range_trigger, toolbar_actions,
    toolbar_menu_trigger, toolbar_refresh_button, toolbar_status, toolbar_tabs, toolbar_views,
    SegmentOption, ToolbarSearch,
};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::data::{ms_to_naive, naive_to_ms, Mode, Range, SortKey, Source};
use super::{InstanceHistoryPage, Scope, Status};
use crate::confusables::to_search_key;
use crate::dialogs::instance_history::rows::Memo;
use crate::entity::text::date_prefs;
use crate::session::Session;

/// One row of the user picker (`TargetOption`).
#[derive(Clone)]
struct TargetOption {
    value: String,
    label: String,
    icon_url: String,
    /// When a player found in the game log was last seen.
    subline: Option<String>,
}

/// What the picker's options are made from.
#[derive(PartialEq)]
struct OptionsKey {
    roster_revision: u64,
    current_user: String,
    endpoint: String,
    /// Your own picture.
    own_icon: String,
    /// The typed text, lowercased.
    query: String,
    /// The game log's players to add, by revision; `None` adds none.
    seen: Option<u64>,
    /// Dates and, through the locale, the fixed labels.
    prefs: DatePrefs,
}

/// The options last built: with thousands of friends they are too many to
/// clone and sort on each draw.
#[derive(Clone, Default)]
pub(super) struct OptionsCache(Rc<RefCell<Memo<OptionsKey, Vec<TargetOption>>>>);

/// `targetOptions`: you first, then the others by name, then players only
/// the game log knows.
fn target_options(
    s: &Session,
    key: &OptionsKey,
    players: &[ResolvedUserRow],
    cx: &App,
) -> Vec<TargetOption> {
    let unnamed = t("view.instance_history.label.unnamed_user", cx).to_string();
    let icon_of = |url: &str| crate::entity::user::image_url(url, 64, &key.endpoint);
    let mut options: Vec<TargetOption> = Vec::new();
    if !key.current_user.is_empty() {
        options.push(TargetOption {
            value: key.current_user.clone(),
            label: t("view.instance_history.label.self", cx).to_string(),
            icon_url: icon_of(&key.own_icon),
            subline: None,
        });
    }
    let mut others: Vec<TargetOption> = s
        .roster
        .friends
        .values()
        .filter(|f| !f.id.is_empty() && f.id != key.current_user)
        .map(|f| TargetOption {
            value: f.id.clone(),
            label: if f.display_name.is_empty() {
                unnamed.clone()
            } else {
                f.display_name.clone()
            },
            icon_url: icon_of(&f.icon_url),
            subline: None,
        })
        .collect();
    others.sort_by_cached_key(|o| o.label.to_lowercase());
    options.extend(others);
    if key.query.is_empty() {
        return options;
    }
    let name_query = to_search_key(&key.query);
    options.retain(|o| {
        to_search_key(&o.label).contains(&name_query) || o.value.to_lowercase().contains(&key.query)
    });
    let listed = options.iter().map(|o| o.value.clone()).collect();
    for (id, player) in unlisted_seen_players(players, listed, &name_query) {
        let subline = (!player.last_seen.is_empty()).then(|| {
            let date = format_date_filter(player.last_seen.as_str(), DateFilter::Date, &key.prefs);
            t_with(
                "view.instance_history.label.last_seen",
                &[("date", date)],
                cx,
            )
            .to_string()
        });
        options.push(TargetOption {
            value: id,
            label: player.display_name.clone(),
            icon_url: String::new(),
            subline,
        });
    }
    options
}

/// The players of `targetOptions` found in the game log: those not listed
/// yet whose current or matched name still holds the typed text.
fn unlisted_seen_players<'a>(
    players: &'a [ResolvedUserRow],
    mut listed: HashSet<String>,
    name_query: &str,
) -> Vec<(String, &'a ResolvedUserRow)> {
    players
        .iter()
        .filter_map(|player| {
            let id = player.user_id.trim().to_string();
            let matches = to_search_key(&player.display_name).contains(name_query)
                || to_search_key(&player.matched_name).contains(name_query);
            (!id.is_empty() && matches && listed.insert(id.clone())).then_some((id, player))
        })
        .collect()
}

/// `handleDateStep`: the day a step lands on, from the available days
/// (newest first).
pub(super) fn step_day(days: &[String], selected: &str, next: bool) -> Option<String> {
    if days.is_empty() {
        return None;
    }
    let mut sorted: Vec<&String> = days.iter().collect();
    sorted.sort_by(|a, b| b.cmp(a));
    let index = sorted.iter().position(|d| d.as_str() == selected);
    if index.is_none() && !next {
        if let Some(earlier) = sorted.iter().find(|d| d.as_str() < selected) {
            return Some((*earlier).clone());
        }
    }
    if let Some(index) = index {
        let target = if next {
            index.checked_sub(1)
        } else {
            Some(index + 1)
        };
        if let Some(day) = target.and_then(|i| sorted.get(i)) {
            return Some((*day).clone());
        }
    }
    let fallback = if next { sorted.first() } else { sorted.last() };
    fallback.map(|d| (*d).clone())
}

impl InstanceHistoryPage {
    pub(super) fn toolbar(
        &self,
        scope: &Scope,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let p = theme(cx).palette().clone();
        let is_day = scope.is_day;

        let tabs_this = this.clone();
        let tabs = toolbar_tabs(
            "ih-mode",
            &[
                SegmentOption::new(t("view.instance_history.mode.search", cx)),
                SegmentOption::new(t("view.instance_history.mode.day", cx)),
            ],
            usize::from(is_day),
            move |index, _, cx| {
                let mode = if index == 1 { Mode::Day } else { Mode::Search };
                tabs_this.update(cx, |s, cx| s.change_mode(mode, cx));
            },
        );
        let views = toolbar_views()
            .flex_wrap()
            .child(self.target_picker(scope, cx))
            .child(div().flex_none().w(px(1.)).h(px(20.)).bg(p.get("border")))
            .child(tabs)
            .children(is_day.then(|| self.date_controls(cx)));

        let search = (!is_day).then(|| {
            let range = self.range.range;
            let value = DateTimeRangeValue {
                from: range.from.map(ms_to_naive),
                to: range.to.map(ms_to_naive),
            };
            let (prefs, week) = {
                let s = self.session.read(cx);
                (date_prefs(s), s.week_start())
            };
            let today = chrono::Local::now().date_naive();
            let user_set = self.range.source == Source::User;
            let labels = PickerLabels {
                placeholder: t("view.instance_history.label.date_range", cx),
                start: t("view.instance_history.label.start", cx),
                end: t("view.instance_history.label.end", cx),
                clear: t("common.actions.clear", cx),
                confirm: t("common.actions.confirm", cx),
            };
            let change_this = this.clone();
            let picker = DateTimeRangePicker::new("ih-range", value, labels, today, move |state| {
                search_date_range_trigger("ih-range-trigger", state.label.clone(), user_set)
            })
            .format(move |time| format_compact_date_time(naive_to_ms(time), &prefs))
            .minute_step(15)
            .disabled_after(today)
            .week_start(week)
            .align(Align::End)
            .on_change(move |value, _, cx| {
                let range = Range {
                    from: value.from.map(naive_to_ms),
                    to: value.to.map(naive_to_ms),
                };
                change_this.update(cx, |s, cx| s.change_date_range(range, cx));
            });
            let clear_this = this.clone();
            div().flex_none().child(
                ToolbarSearch::new("ih-search", &self.search)
                    .trailing(picker)
                    .on_clear(move |_, cx| {
                        clear_this.update(cx, |s, cx| {
                            s.query.clear();
                            cx.notify();
                        })
                    }),
            )
        });

        let refresh_this = this;
        let refresh = toolbar_refresh_button(
            "ih-refresh",
            self.rows_status == Status::Running,
            scope.active_user.is_empty(),
            move |_, cx| refresh_this.update(cx, |s, cx| s.refresh(cx)),
            cx,
        );
        let actions = toolbar_actions()
            .child(refresh)
            .children((!is_day).then(|| self.view_menu(cx)));

        let error = match &self.rows_status {
            Status::Error(message) => Some(
                toolbar_status(SharedString::from(message.clone()), cx)
                    .text_color(p.get("destructive")),
            ),
            _ => None,
        };
        page_toolbar()
            .child(
                page_toolbar_row()
                    .child(views)
                    .children(search)
                    .child(actions),
            )
            .children(error)
            .into_any_element()
    }

    /// The user picker: a popover with a search and the known users.
    fn target_picker(&self, scope: &Scope, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let session = self.session.clone();
        let self_label = t("view.instance_history.label.self", cx).to_string();
        let active = scope.active_user.clone();
        let label = if !active.is_empty() && active == scope.current_user {
            self_label
        } else {
            self.users
                .name(&active, &session, cx)
                .filter(|n| !n.is_empty())
                .or_else(|| {
                    self.picked_player
                        .as_ref()
                        .filter(|(id, _)| *id == active)
                        .map(|(_, name)| name.clone())
                })
                .unwrap_or_else(|| t("view.instance_history.label.selected_user", cx).to_string())
        };

        let key = {
            let s = self.session.read(cx);
            let own_icon = [
                "userIcon",
                "profilePicOverride",
                "currentAvatarThumbnailImageUrl",
            ]
            .iter()
            .find_map(|k| {
                s.current_user
                    .get(*k)
                    .and_then(serde_json::Value::as_str)
                    .filter(|v| !v.is_empty())
            })
            .unwrap_or("")
            .to_string();
            let add_seen = !self.seen_query.is_empty() && self.seen_players.0 == scope.current_user;
            OptionsKey {
                roster_revision: s.roster_revision,
                current_user: scope.current_user.clone(),
                endpoint: s.endpoint.clone(),
                own_icon,
                query: self.target_query.trim().to_lowercase(),
                seen: add_seen.then_some(self.seen_revision),
                prefs: date_prefs(s),
            }
        };
        let players = self.seen_players.1.clone();
        let cache = self.target_options.clone();

        let input = self.target_search.clone();
        let empty_text = t("empty_state.search_no_results", cx);
        let selected = active;
        Popover::new(
            "ih-target",
            Button::new("ih-target-trigger", label)
                .variant(ButtonVariant::Outline)
                .icon("user-round")
                .icon_end("chevrons-up-down"),
        )
        .align(Align::Start)
        .width(384.)
        .content(move |close, window, cx| {
            // Built only while the picker is open.
            let options = cache.0.borrow_mut().get(key, |key| {
                let players: &[ResolvedUserRow] = if key.seen.is_some() { &players } else { &[] };
                target_options(session.read(cx), key, players, cx)
            });
            let p = theme(cx).palette().clone();
            let muted = p.get("muted-foreground");
            let body: AnyElement = if options.is_empty() {
                div()
                    .p(px(12.))
                    .text_size(px(text::XS))
                    .text_color(muted)
                    .child(empty_text.clone())
                    .into_any_element()
            } else {
                let rows = options.clone();
                let (this, close, selected) = (this.clone(), close.clone(), selected.clone());
                let hover = p.get("state-hover-surface");
                let selected_bg = p.get("muted");
                let (border, fg, muted) = (p.get("border"), p.get("foreground"), muted);
                let scroll = vrcx_0_native_kit::smooth_scroll::uniform_handle(
                    "ih-target-scroll",
                    window,
                    cx,
                );
                let list =
                    gpui::uniform_list("ih-target-list", options.len(), move |range, _, _| {
                        range
                            .map(|i| {
                                let option = rows[i].clone();
                                let (this, close) = (this.clone(), close.clone());
                                let value = option.value.clone();
                                let name = option.label.clone();
                                let is_selected = option.value == selected;
                                let initial: String = option
                                    .label
                                    .chars()
                                    .next()
                                    .map(|c| c.to_uppercase().collect())
                                    .unwrap_or_default();
                                div()
                                    .id(("ih-target-row", i))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .h(px(36.))
                                    .px(px(8.))
                                    .mx(px(4.))
                                    .rounded(radius_md())
                                    .cursor_pointer()
                                    .text_size(px(text::SM))
                                    .when(is_selected, |el| el.bg(selected_bg))
                                    .hover(move |s| s.bg(hover))
                                    .on_click(move |_, window, cx| {
                                        this.update(cx, |s, cx| {
                                            s.picked_player = Some((value.clone(), name.clone()));
                                            s.apply_target(&value, cx);
                                        });
                                        close(window, cx);
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_none()
                                            .items_center()
                                            .justify_center()
                                            .size(px(24.))
                                            .rounded_full()
                                            .overflow_hidden()
                                            .border_1()
                                            .border_color(border)
                                            .text_size(px(10.))
                                            .text_color(muted)
                                            .map(|el| {
                                                if option.icon_url.is_empty() {
                                                    el.child(initial)
                                                } else {
                                                    el.child(
                                                        RemoteImage::new(SharedString::from(
                                                            option.icon_url.clone(),
                                                        ))
                                                        .size_hint(24.)
                                                        .rounded(12.),
                                                    )
                                                }
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .line_height(px(text::SM_LINE))
                                                    .child(option.label),
                                            )
                                            .children(option.subline.map(|subline| {
                                                div()
                                                    .truncate()
                                                    .text_size(px(text::XS))
                                                    .line_height(px(text::XS_LINE))
                                                    .text_color(muted)
                                                    .child(subline)
                                            })),
                                    )
                                    .when(is_selected, |el| {
                                        el.child(vrcx_0_native_kit::components::icon(
                                            "check", 16., fg,
                                        ))
                                    })
                            })
                            .collect::<Vec<_>>()
                    })
                    .track_scroll(&scroll)
                    .size_full();
                div()
                    .relative()
                    .size_full()
                    .child(list)
                    .child(vrcx_0_native_kit::smooth_scroll::smooth_wheel(
                        "ih-target-smooth",
                        vrcx_0_native_kit::smooth_scroll::ScrollTarget::uniform(&scroll),
                        window,
                        cx,
                    ))
                    .into_any_element()
            };
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(TextInput::new(&input))
                .child(
                    div()
                        .h(px(288.))
                        .rounded(radius_md())
                        .border_1()
                        .border_color(p.get("border"))
                        .overflow_hidden()
                        .child(body),
                )
        })
        .into_any_element()
    }

    /// `InstanceActivityDateControls`: the previous / next day and the day
    /// picker.
    fn date_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let days = self.view_days.clone();
        let selected = self.view_day.clone();
        let latest = days.iter().max().cloned();
        let earliest = days.iter().min().cloned();
        let next_disabled = latest.as_ref().is_none_or(|l| selected >= *l);
        let prev_disabled = earliest.as_ref().is_none_or(|e| selected == *e);
        let running = self.activity_status == Status::Running;

        let step = |id: &'static str,
                    icon: &'static str,
                    tip_key: &str,
                    next: bool,
                    disabled: bool,
                    cx: &mut Context<Self>| {
            let (this, days, selected) = (cx.entity(), days.clone(), selected.clone());
            hint_tooltip(
                SharedString::from(format!("{id}-tip")),
                Button::new(id, "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Icon)
                    .icon(icon)
                    .disabled(disabled)
                    .on_click(move |_, _, cx| {
                        if let Some(day) = step_day(&days, &selected, next) {
                            this.update(cx, |s, cx| {
                                s.selected_day = day;
                                cx.notify();
                            });
                        }
                    }),
                t(tip_key, cx),
            )
        };
        let previous = step(
            "ih-day-prev",
            "chevron-left",
            "view.charts.instance_activity.previous_day",
            false,
            prev_disabled,
            cx,
        );
        let next = step(
            "ih-day-next",
            "chevron-right",
            "view.charts.instance_activity.next_day",
            true,
            next_disabled,
            cx,
        );

        let (prefs, week) = {
            let s = self.session.read(cx);
            (date_prefs(s), s.week_start())
        };
        let text_label = if selected.is_empty() {
            String::new()
        } else {
            format_date_label(&selected, &prefs)
        };
        let trigger = Button::new("ih-day-trigger", text_label)
            .variant(ButtonVariant::Outline)
            .icon("calendar-days")
            .disabled(running);
        let picker: AnyElement = if running {
            trigger.into_any_element()
        } else {
            let calendar = self.calendar.clone();
            let date = chrono::NaiveDate::parse_from_str(&selected, "%Y-%m-%d").ok();
            let today = chrono::Local::now().date_naive();
            let with_records = days.clone();
            let marked = std::rc::Rc::new(
                days.iter()
                    .filter_map(|day| chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok())
                    .collect::<std::collections::HashSet<_>>(),
            );
            Popover::new("ih-day-picker", trigger)
                .align(Align::Start)
                .fit()
                .flush()
                .content(move |close, _, cx| {
                    calendar.update(cx, |state, _| {
                        let wanted = Selection::Single(date);
                        if state.selection() != wanted {
                            state.set_selection(wanted);
                            if let Some(date) = date {
                                state.show_month(date);
                            }
                        }
                        state.set_week_start(week);
                        state.set_today(today);
                        state.set_disabled_after(Some(today));
                        state.set_marked(marked.clone());
                        let (this, close) = (this.clone(), close.clone());
                        let with_records = with_records.clone();
                        state.on_select(move |selection, window, cx| {
                            if let Selection::Single(Some(day)) = selection {
                                let key = day.format("%Y-%m-%d").to_string();
                                // A day with no visits keeps the picker
                                // open: choosing it would show the newest.
                                if !with_records.contains(&key) {
                                    return;
                                }
                                this.update(cx, |s, cx| {
                                    s.selected_day = key;
                                    cx.notify();
                                });
                                close(window, cx);
                            }
                        });
                    });
                    div()
                        .p(px(8.))
                        .child(Calendar::new("ih-day-calendar", &calendar))
                })
                .into_any_element()
        };
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex().items_center().child(previous).child(next))
            .child(picker)
            .into_any_element()
    }

    /// `ToolbarViewMenu` with the sort field and switch.
    fn view_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let keys = [SortKey::Date, SortKey::Location, SortKey::Duration];
        let labels: Vec<SharedString> = vec![
            t("table.previous_instances.date", cx),
            t("dialog.previous_instances.label.location", cx),
            t("table.previous_instances.time", cx),
        ];
        let selected = keys
            .iter()
            .position(|k| *k == self.sort_key)
            .unwrap_or_default();
        let descending = self.sort_desc;
        let sort_label = t("dialog.previous_instances.label.sort_by", cx);
        let desc_label = t("dialog.previous_instances.label.sort_descending", cx);
        Popover::new(
            "ih-view-menu",
            toolbar_menu_trigger(
                "ih-view-trigger",
                "settings-2",
                t("common.actions.view_options", cx),
            ),
        )
        .align(Align::End)
        .width(288.)
        .content(move |_, _, cx| {
            let (sort_this, desc_this) = (this.clone(), this.clone());
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(label(sort_label.clone(), cx))
                        .child(
                            Select::new("ih-sort", labels.clone(), selected, 264.).on_change(
                                move |index, _, cx| {
                                    sort_this.update(cx, |s, cx| {
                                        s.sort_key = keys[index.min(2)];
                                        cx.notify();
                                    })
                                },
                            ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(label(desc_label.clone(), cx))
                        .child(Switch::new("ih-sort-desc", descending).on_change(
                            move |value, _, cx| {
                                desc_this.update(cx, |s, cx| {
                                    s.sort_desc = value;
                                    cx.notify();
                                })
                            },
                        )),
                )
        })
        .into_any_element()
    }

    /// The day panel's `InstanceActivitySettingsPopover`.
    pub(super) fn settings_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let (width, solo, no_friend) = (self.bar_width, self.solo_visible, self.no_friend_visible);
        let header = t("view.charts.instance_activity.settings.header", cx);
        let (width_label, solo_label, no_friend_label) = (
            t("view.charts.instance_activity.settings.bar_width", cx),
            t(
                "view.charts.instance_activity.settings.show_solo_instance",
                cx,
            ),
            t(
                "view.charts.instance_activity.settings.show_no_friend_instance",
                cx,
            ),
        );
        Popover::new(
            "ih-activity-settings",
            vrcx_0_native_kit::overlay::Tipped::new(
                "ih-activity-settings-tip",
                Button::new("ih-activity-settings-trigger", "")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Icon)
                    .icon("settings-2"),
                header,
            ),
        )
        .align(Align::End)
        .width(288.)
        .content(move |_, _, _| {
            let row = |title: SharedString, control: AnyElement| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .h(px(32.))
                    .text_size(px(text::SM))
                    .child(div().flex_none().child(title))
                    .child(control)
            };
            let (width_this, solo_this, no_friend_this) =
                (this.clone(), this.clone(), this.clone());
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(row(
                    width_label.clone(),
                    div()
                        .w(px(160.))
                        .child(
                            vrcx_0_native_kit::forms::Slider::new("ih-bar-width", vec![width])
                                .range(1., 50.)
                                .on_change(move |values, _, cx| {
                                    if let Some(value) = values.first().copied() {
                                        width_this.update(cx, |s, cx| s.set_bar_width(value, cx));
                                    }
                                }),
                        )
                        .into_any_element(),
                ))
                .child(row(
                    solo_label.clone(),
                    Switch::new("ih-solo", solo)
                        .on_change(move |value, _, cx| {
                            solo_this.update(cx, |s, cx| s.set_solo_visible(value, cx))
                        })
                        .into_any_element(),
                ))
                .child(row(
                    no_friend_label.clone(),
                    Switch::new("ih-no-friend", no_friend)
                        .on_change(move |value, _, cx| {
                            no_friend_this.update(cx, |s, cx| s.set_no_friend_visible(value, cx))
                        })
                        .into_any_element(),
                ))
        })
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn days() -> Vec<String> {
        ["2026-01-05", "2026-01-03", "2026-01-01"]
            .iter()
            .map(|d| d.to_string())
            .collect()
    }

    #[test]
    fn steps_between_available_days() {
        assert_eq!(
            step_day(&days(), "2026-01-03", false).as_deref(),
            Some("2026-01-01")
        );
        assert_eq!(
            step_day(&days(), "2026-01-03", true).as_deref(),
            Some("2026-01-05")
        );
        // Off the list: the next earlier day, or the ends.
        assert_eq!(
            step_day(&days(), "2026-01-04", false).as_deref(),
            Some("2026-01-03")
        );
        assert_eq!(
            step_day(&days(), "2026-01-01", false).as_deref(),
            Some("2026-01-01")
        );
        assert_eq!(step_day(&[], "x", true), None);
    }
}

#[cfg(test)]
mod seen_player_tests {
    use super::*;

    fn player(id: &str, name: &str) -> ResolvedUserRow {
        ResolvedUserRow {
            user_id: id.into(),
            display_name: name.into(),
            matched_name: name.into(),
            is_friend: false,
            encounter_count: 1,
            last_seen: String::new(),
        }
    }

    #[test]
    fn offers_players_from_the_game_log_that_are_not_already_listed() {
        let players = [
            player("usr_other", "Other User"),
            player("usr_stranger", "Old Stranger"),
            player("usr_nobody", "Nobody"),
        ];
        let listed = HashSet::from(["usr_other".to_string()]);
        let ids: Vec<String> = unlisted_seen_players(&players, listed, &to_search_key("er"))
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(ids, ["usr_stranger"]);
    }
}
