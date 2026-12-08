//! `ActivityFilterDialog` of `WristFeedNotificationsDialog.tsx` and its
//! seven wrappers (`DesktopNotificationsDialog`, `DesktopWidgetActivityDialog`,
//! `TtsNotificationsDialog`, `WebhookNotificationsDialog`, and the wrist,
//! VR and HMD ones the VR tab uses): a category list on the left and one
//! scope select per activity type on the right, saved through the runtime
//! host's `set_notification_activity_filters` (`appNotificationActivityFiltersSet`).
//!
//! Group favourites for `group.instanceOpened` come from the saved group
//! collections, which the native app does not load yet, so that type shows
//! the "no groups" summary.

use std::collections::HashMap;

use gpui::{div, prelude::*, AnyElement, App, Context, SharedString, Window};
use serde_json::{json, Map, Value};
use vrcx_0_application_activity::activity_type_definitions;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::{DropdownMenu, MenuItem, Select};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, radius_xl, text, theme};

use super::host;
use crate::entity::actions::toast;
use crate::settings::state::Prefs;

/// The surface whose filters a dialog edits (the wrist, VR and HMD ones are
/// for the VR tab).
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FilterSurface {
    Wrist,
    Vr,
    Hmd,
    Desktop,
    Widget,
    Webhook,
    Tts,
}

impl FilterSurface {
    fn dialog_id(self) -> &'static str {
        match self {
            Self::Wrist => "settings-filters-wrist",
            Self::Vr => "settings-filters-vr",
            Self::Hmd => "settings-filters-hmd",
            Self::Desktop => "settings-filters-desktop",
            Self::Widget => "settings-filters-widget",
            Self::Webhook => "settings-filters-webhook",
            Self::Tts => "settings-filters-tts",
        }
    }
    /// The snapshot key (and, but for the wrist, the config key).
    fn snapshot_key(self) -> &'static str {
        match self {
            Self::Wrist => "overlayActivityFilters",
            Self::Vr => "vrNotificationActivityFilters",
            Self::Hmd => "hmdNotificationActivityFilters",
            Self::Desktop => "desktopNotificationActivityFilters",
            Self::Widget => "desktopWidgetActivityFilters",
            Self::Webhook => "webhookActivityFilters",
            Self::Tts => "ttsNotificationActivityFilters",
        }
    }
    fn serde_name(self) -> &'static str {
        match self {
            Self::Wrist => "wrist",
            Self::Vr => "vr",
            Self::Hmd => "hmd",
            Self::Desktop => "desktop",
            Self::Widget => "widget",
            Self::Webhook => "webhook",
            Self::Tts => "tts",
        }
    }
    fn title_key(self) -> &'static str {
        match self {
            Self::Wrist => "dialog.wrist_feed_notifications.title",
            Self::Vr => "dialog.vr_notifications.title",
            Self::Hmd => "dialog.hmd_notifications.title",
            Self::Desktop => "dialog.desktop_notifications.title",
            Self::Widget => "dialog.desktop_widget.title",
            Self::Webhook => "dialog.webhook_notifications.title",
            Self::Tts => "dialog.tts_notifications.title",
        }
    }
    fn description_key(self) -> &'static str {
        match self {
            Self::Wrist => "dialog.wrist_feed_notifications.description",
            Self::Vr => "dialog.vr_notifications.description",
            Self::Hmd => "dialog.hmd_notifications.description",
            Self::Desktop => "dialog.desktop_notifications.description",
            Self::Widget => "dialog.desktop_widget.description",
            Self::Webhook => "dialog.webhook_notifications.description",
            Self::Tts => "dialog.tts_notifications.description",
        }
    }
    /// The definition field holding this surface's recommended scope; none
    /// for the webhook (everything off).
    fn default_field(self) -> Option<&'static str> {
        match self {
            Self::Wrist => Some("wristDefaultScope"),
            Self::Vr | Self::Hmd => Some("alertDefaultScope"),
            Self::Desktop => Some("desktopDefaultScope"),
            Self::Widget => Some("widgetDefaultScope"),
            Self::Tts => Some("ttsDefaultScope"),
            Self::Webhook => None,
        }
    }
}

struct Definition {
    key: String,
    category: String,
    scopes: Vec<String>,
    default_scope: String,
}

/// One type's rule: the scope and the selected favourite groups (`None` is
/// `'all'`).
#[derive(Clone)]
struct Rule {
    scope: String,
    groups: Option<Vec<String>>,
}

const GROUP_TYPE: &str = "group.instanceOpened";

fn definitions(surface: FilterSurface) -> Vec<Definition> {
    let value = serde_json::to_value(activity_type_definitions()).unwrap_or(Value::Null);
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(Definition {
                        key: text(item, "key")?,
                        category: text(item, "category")?,
                        scopes: item
                            .get("allowedScopes")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .filter_map(Value::as_str)
                                    .map(str::to_string)
                                    .collect()
                            })
                            .unwrap_or_default(),
                        default_scope: surface
                            .default_field()
                            .and_then(|f| text(item, f))
                            .unwrap_or_else(|| "off".into()),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn stored_rules(prefs: &Prefs, surface: FilterSurface, cx: &App) -> HashMap<String, Rule> {
    let mut rules = HashMap::new();
    let Some(profile) = prefs.json(surface.snapshot_key(), cx) else {
        return rules;
    };
    if let Some(types) = profile.get("types").and_then(Value::as_object) {
        for (key, rule) in types {
            let scope = rule
                .get("scope")
                .and_then(Value::as_str)
                .unwrap_or("off")
                .to_string();
            let groups = rule
                .get("favoriteGroupKeys")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                });
            rules.insert(key.clone(), Rule { scope, groups });
        }
    }
    rules
}

/// Writes a value the preferences table does not define: the snapshot key
/// and the config row (`settings/state.rs` `Prefs` only knows its table).
pub fn write_raw(
    prefs: &Prefs,
    snapshot_key: &str,
    config_key: &'static str,
    value: Value,
    config_text: String,
    cx: &mut App,
) {
    prefs.session().update(cx, |s, cx| {
        if !s.preferences.is_object() {
            s.preferences = json!({});
        }
        s.preferences[snapshot_key] = value;
        s.set_config(vec![(config_key, config_text)], cx);
        cx.notify();
    });
}

/// `DialogFooter` on the dialog host's muted band, with `left` and `right`
/// button groups.
pub fn footer(left: Vec<AnyElement>, right: Vec<AnyElement>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .child(div().flex().gap(px(8.)).children(left))
        .child(div().flex().gap(px(8.)).children(right))
        .into_any_element()
}

pub fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    1024f32.min(f32::from(viewport.width) - 32.)
}

struct FiltersDialog {
    prefs: Prefs,
    surface: FilterSurface,
    definitions: Vec<Definition>,
    categories: Vec<String>,
    selected: usize,
    draft: HashMap<String, Rule>,
    /// (key, label) of the favourite friend groups.
    friend_groups: Vec<(String, String)>,
}

impl FiltersDialog {
    fn rule(&self, def: &Definition) -> Rule {
        self.draft.get(&def.key).cloned().unwrap_or(Rule {
            scope: def.default_scope.clone(),
            groups: None,
        })
    }

    fn update_rule(&mut self, key: &str, f: impl FnOnce(&mut Rule)) {
        let rule = self.draft.entry(key.to_string()).or_insert(Rule {
            scope: "off".into(),
            groups: None,
        });
        f(rule);
    }

    fn options_for(&self, key: &str) -> Vec<(String, String)> {
        if key == GROUP_TYPE {
            Vec::new()
        } else {
            self.friend_groups.clone()
        }
    }

    fn set_scope(&mut self, key: &str, scope: &str) {
        if key == GROUP_TYPE && scope == "selectedFavorites" {
            // No saved group collections to pick from: stays off.
            let first = self.options_for(key).first().map(|g| g.0.clone());
            self.update_rule(key, |r| match first {
                Some(k) => {
                    r.scope = scope.into();
                    r.groups = Some(vec![k]);
                }
                None => {
                    r.scope = "off".into();
                    r.groups = None;
                }
            });
            return;
        }
        self.update_rule(key, |r| r.scope = scope.into());
    }

    fn toggle_group(&mut self, key: &str, group: &str) {
        let current = self.draft.get(key).and_then(|r| r.groups.clone());
        let next: Vec<String> = match current {
            None => vec![group.to_string()],
            Some(list) if list.iter().any(|g| g == group) => {
                list.into_iter().filter(|g| g != group).collect()
            }
            Some(mut list) => {
                list.push(group.to_string());
                list
            }
        };
        if key == GROUP_TYPE && next.is_empty() {
            self.update_rule(key, |r| {
                r.scope = "off".into();
                r.groups = None;
            });
            return;
        }
        self.update_rule(key, |r| {
            r.groups = if next.is_empty() { None } else { Some(next) }
        });
    }

    fn toggle_all_groups(&mut self, key: &str, checked: bool) {
        let first = self.options_for(key).first().map(|g| g.0.clone());
        self.update_rule(key, |r| {
            r.groups = if checked {
                None
            } else {
                first.map(|k| vec![k])
            };
        });
    }

    fn summary(&self, key: &str, groups: &Option<Vec<String>>, cx: &App) -> SharedString {
        let options = self.options_for(key);
        if options.is_empty() {
            return if key == GROUP_TYPE {
                t("saved_group_favorites.notification_empty", cx)
            } else {
                t("dialog.wrist_feed_notifications.favorite_groups.empty", cx)
            };
        }
        match groups {
            None => t(
                "dialog.wrist_feed_notifications.favorite_groups.all_groups",
                cx,
            ),
            Some(list) if list.is_empty() => t(
                "dialog.wrist_feed_notifications.favorite_groups.all_groups",
                cx,
            ),
            Some(list) if list.len() == 1 => options
                .iter()
                .find(|(k, _)| *k == list[0])
                .map(|(_, l)| l.clone())
                .unwrap_or_else(|| list[0].clone())
                .into(),
            Some(list) => t_with(
                "dialog.wrist_feed_notifications.favorite_groups.group_count",
                &[("count", list.len().to_string())],
                cx,
            ),
        }
    }

    fn reset_recommended(&mut self) {
        self.draft = self
            .definitions
            .iter()
            .map(|d| {
                (
                    d.key.clone(),
                    Rule {
                        scope: d.default_scope.clone(),
                        groups: None,
                    },
                )
            })
            .collect();
    }

    /// `saveDraft`: the draft goes to the runtime, which normalizes it,
    /// stores it and applies it to the live router.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut types = Map::new();
        for (key, rule) in &self.draft {
            types.insert(
                key.clone(),
                json!({
                    "scope": rule.scope,
                    "favoriteGroupKeys": match &rule.groups {
                        Some(list) => json!(list),
                        None => json!("all"),
                    },
                }),
            );
        }
        let input = json!({
            "surface": self.surface.serde_name(),
            "filters": { "version": 1, "types": types },
        });
        let Ok(input) = serde_json::from_value::<
            vrcx_0_application_activity::notification::NotificationActivityFiltersSetInput,
        >(input) else {
            return;
        };
        let Some(backend) = self.prefs.session().read(cx).backend.clone() else {
            return;
        };
        let surface = self.surface;
        cx.spawn_in(window, async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.set_notification_activity_filters(input)
                        .map(|profile| serde_json::to_value(profile).unwrap_or(Value::Null))
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Some(Ok(profile)) => {
                    this.prefs.session().update(cx, |s, cx| {
                        if !s.preferences.is_object() {
                            s.preferences = json!({});
                        }
                        s.preferences[surface.snapshot_key()] = profile;
                        cx.notify();
                    });
                    host::close(surface.dialog_id(), window, cx);
                }
                Some(Err(message)) => toast(ToastKind::Error, message, cx),
                None => {}
            });
        })
        .detach();
    }
}

impl Render for FiltersDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let dialog = cx.entity().downgrade();
        let category = self.categories.get(self.selected).cloned();

        let list = self.categories.iter().enumerate().map(|(ix, c)| {
            let active = ix == self.selected;
            div()
                .id(("filters-category", ix))
                .flex()
                .flex_col()
                .gap(px(2.))
                .w_full()
                .px(px(12.))
                .py(px(10.))
                .rounded(radius_md())
                .cursor_pointer()
                .when(active, |d| d.bg(p.get("accent")))
                .hover(|s| s.bg(p.get("accent")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = ix;
                    cx.notify();
                }))
                .child(
                    div()
                        .text_size(px(text::SM))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(t(
                            &format!("dialog.wrist_feed_notifications.categories.{c}.label"),
                            cx,
                        )),
                )
                .child(
                    div()
                        .text_size(px(text::XS))
                        .text_color(p.get("muted-foreground"))
                        .child(t(
                            &format!("dialog.wrist_feed_notifications.categories.{c}.description"),
                            cx,
                        )),
                )
        });

        let mut right = div().flex().flex_col().flex_1().min_w_0().gap(px(12.));
        if let Some(c) = &category {
            right = right.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .pb(px(12.))
                    .border_b_1()
                    .border_color(p.get("border"))
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(t(
                        &format!("dialog.wrist_feed_notifications.categories.{c}.label"),
                        cx,
                    )))
                    .child(field_description(
                        t(
                            &format!("dialog.wrist_feed_notifications.categories.{c}.description"),
                            cx,
                        ),
                        cx,
                    ))
                    .child(field_description(
                        t(
                            &format!("dialog.wrist_feed_notifications.categories.{c}.example"),
                            cx,
                        ),
                        cx,
                    )),
            );
        }

        let rows: Vec<AnyElement> = self
            .definitions
            .iter()
            .filter(|d| Some(&d.category) == category.as_ref())
            .enumerate()
            .map(|(ix, def)| {
                let rule = self.rule(def);
                let key = def.key.clone();
                let group_type = key == GROUP_TYPE;
                let scope_label = |scope: &str, cx: &App| -> SharedString {
                    match (group_type, scope) {
                        (true, "allFavorites") => t("saved_group_favorites.scope_all", cx),
                        (true, "selectedFavorites") => {
                            t("saved_group_favorites.scope_selected", cx)
                        }
                        _ => t(
                            &format!("dialog.wrist_feed_notifications.scopes.{scope}"),
                            cx,
                        ),
                    }
                };
                let labels: Vec<SharedString> =
                    def.scopes.iter().map(|s| scope_label(s, cx)).collect();
                let selected = def
                    .scopes
                    .iter()
                    .position(|s| *s == rule.scope)
                    .unwrap_or(0);
                let scopes = def.scopes.clone();
                let select =
                    Select::new(("filters-scope", ix), labels, selected, 224.).on_change({
                        let dialog = dialog.clone();
                        let key = key.clone();
                        move |index, _, cx| {
                            if let Some(scope) = scopes.get(index) {
                                let scope = scope.clone();
                                let key = key.clone();
                                let _ = dialog.update(cx, |d, cx| {
                                    d.set_scope(&key, &scope);
                                    cx.notify();
                                });
                            }
                        }
                    });

                let uses_groups = rule.scope == "selectedFavorites"
                    && (!group_type || rule.scope == "selectedFavorites");
                let group_menu = uses_groups.then(|| {
                    let options = self.options_for(&key);
                    let summary = self.summary(&key, &rule.groups, cx);
                    let mut menu = DropdownMenu::new(
                        ("filters-groups", ix),
                        Button::new(("filters-groups-trigger", ix), summary)
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .icon_end("chevron-down")
                            .disabled(options.is_empty()),
                    )
                    .width(288.);
                    if !group_type {
                        let dialog = dialog.clone();
                        let key = key.clone();
                        menu = menu.entry(
                            MenuItem::new(t(
                                "dialog.wrist_feed_notifications.favorite_groups.all_groups",
                                cx,
                            ))
                            .checked(rule.groups.is_none())
                            .on_select(move |_, cx| {
                                let key = key.clone();
                                let _ = dialog.update(cx, |d, cx| {
                                    let all = d
                                        .draft
                                        .get(&key)
                                        .map(|r| r.groups.is_none())
                                        .unwrap_or(true);
                                    d.toggle_all_groups(&key, !all);
                                    cx.notify();
                                });
                            }),
                        );
                    }
                    for (group_key, label) in options {
                        let checked = rule.groups.as_ref().is_some_and(|g| g.contains(&group_key));
                        let dialog = dialog.clone();
                        let key = key.clone();
                        menu = menu.entry(MenuItem::new(label).checked(checked).on_select(
                            move |_, cx| {
                                let (key, group_key) = (key.clone(), group_key.clone());
                                let _ = dialog.update(cx, |d, cx| {
                                    d.toggle_group(&key, &group_key);
                                    cx.notify();
                                });
                            },
                        ));
                    }
                    menu
                });

                let label = if group_type {
                    t("saved_group_favorites.notification_type", cx)
                } else {
                    t(
                        &format!(
                            "dialog.wrist_feed_notifications.types.{}",
                            key.replace('.', "_")
                        ),
                        cx,
                    )
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(10.))
                    .when(ix > 0, |d| d.border_t_1().border_color(p.get("border")))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(text::SM))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(px(224.))
                            .gap(px(8.))
                            .child(select)
                            .children(group_menu),
                    )
                    .into_any_element()
            })
            .collect();
        right = right.child(
            ScrollArea::new("filters-rows")
                .max_h(px(380.))
                .rounded(radius_md())
                .border_1()
                .border_color(p.get("border"))
                .child(div().flex().flex_col().children(rows)),
        );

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
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(t(self.surface.title_key(), cx)),
                    )
                    .child(field_description(t(self.surface.description_key(), cx), cx)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(20.))
                    .child(
                        ScrollArea::new("filters-categories")
                            .w(px(288.))
                            .max_h(px(440.))
                            .flex_none()
                            .child(div().flex().flex_col().gap(px(4.)).children(list)),
                    )
                    .child(right),
            )
    }
}

/// Opens the filters dialog of `surface` (`setDesktopNotificationsDialogOpen(true)`
/// and its siblings).
pub fn open(surface: FilterSurface, prefs: &Prefs, window: &mut Window, cx: &mut App) {
    let defs = definitions(surface);
    let mut categories: Vec<String> = Vec::new();
    for d in &defs {
        if !categories.contains(&d.category) {
            categories.push(d.category.clone());
        }
    }
    let friend_groups = prefs.session().read(cx).favorite_group_items.clone();
    let dialog = cx.new(|cx| {
        let _ = cx;
        FiltersDialog {
            prefs: prefs.clone(),
            surface,
            definitions: defs,
            categories,
            selected: 0,
            draft: stored_rules(prefs, surface, cx),
            friend_groups,
        }
    });
    let footer_dialog = dialog.clone();
    host::open(
        surface.dialog_id(),
        dialog,
        host::DialogSpec::popover(dialog_width).footer(move |_, cx| {
            let loaded = !footer_dialog.read(cx).definitions.is_empty();
            let reset = footer_dialog.clone();
            let save = footer_dialog.clone();
            footer(
                vec![Button::new("filters-reset", t("common.actions.reset", cx))
                    .variant(ButtonVariant::Outline)
                    .icon("rotate-ccw")
                    .disabled(!loaded)
                    .on_click(move |_, _, cx| {
                        reset.update(cx, |d, cx| {
                            d.reset_recommended();
                            cx.notify();
                        });
                    })
                    .into_any_element()],
                vec![
                    Button::new("filters-cancel", t("common.actions.cancel", cx))
                        .variant(ButtonVariant::Outline)
                        .on_click(move |_, window, cx| host::close(surface.dialog_id(), window, cx))
                        .into_any_element(),
                    Button::new("filters-save", t("common.actions.save", cx))
                        .disabled(!loaded)
                        .on_click(move |_, window, cx| {
                            save.update(cx, |d, cx| d.save(window, cx));
                        })
                        .into_any_element(),
                ],
                cx,
            )
        }),
        window,
        cx,
    );
}
