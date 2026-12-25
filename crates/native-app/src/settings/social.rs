//! The Social tab (`SettingsSocialTab.tsx`, `socialSection.ts`): the
//! interaction, friend log, friend bios, hidden feed and favourites cards.
//!
//! Applying live: the group-invite auto-decline (the backend reads it), the
//! hidden-feed users and the two feed switches (the feed
//! reads them), the favourite groups (the feed's favourites-only filter).
//! Persisted in the TSX's config keys with no native consumer yet: the recent
//! action cooldown, auto-declining friend requests, hiding unfriends in the
//! friend log, keeping friend bios up to date and hiding private location
//! changes (and the hide-notifications switch, until native notifications
//! read it). The hidden-feed picker lists the loaded friends (the TSX also
//! offers other known users) and shows no avatars.

use gpui::{
    div, prelude::*, AnyElement, AnyView, App, Context, Entity, SharedString, Subscription, Window,
};
use gpui_component::input::InputState;
use serde_json::Value;
use vrcx_0_native_kit::components::{icon, Button, ButtonSize, ButtonVariant, Switch};
use vrcx_0_native_kit::forms::NumberField;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::layout::ScrollArea;
use vrcx_0_native_kit::overlay::{DropdownMenu, MenuItem};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::fields::{
    self, card, clip_label, options, reset_to, select_row, switch_row, tab_page, Row,
};
use super::state::Prefs;
use super::TabEnv;
use crate::entity::format::parse_int;
use crate::entity::friend_actions::{feed_hidden_users, set_feed_hidden};

pub fn view(env: &TabEnv, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| SocialTab::new(env.clone(), window, cx)).into()
}

/// `MINUTES_PER_DAY`.
const MINUTES_PER_DAY: i64 = 1440;
/// `groupInviteAutoDeclineOptions` (`settingsOptions.ts`).
const GROUP_INVITE_AUTO_DECLINE_OPTIONS: &[(&str, &str)] = &[
    (
        "Off",
        "view.settings.social.interaction.auto_decline_group_invites_off",
    ),
    (
        "NonFriends",
        "view.settings.social.interaction.auto_decline_group_invites_non_friends",
    ),
    (
        "Everyone",
        "view.settings.social.interaction.auto_decline_group_invites_everyone",
    ),
];

/// `normalizeGroupInviteAutoDecline`.
fn normalize_group_invite_auto_decline(value: &str) -> &'static str {
    match value {
        "NonFriends" => "NonFriends",
        "Everyone" => "Everyone",
        _ => "Off",
    }
}

/// The picker's visible rows.
const PICKER_LIMIT: usize = 100;

/// `normalizeRecentActionCooldownMinutes`: 60 when not a number, else 1..=1440.
fn normalize_minutes(raw: &str) -> i64 {
    parse_int(raw).map_or(60, |v| v.clamp(1, MINUTES_PER_DAY))
}

/// `localFavoriteFriendsGroups`.
fn selected_groups(prefs: &Prefs, cx: &App) -> Vec<String> {
    let Some(Value::Array(items)) = prefs.json("localFavoriteFriendsGroups", cx) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

struct SocialTab {
    env: TabEnv,
    prefs: Prefs,
    minutes: Entity<InputState>,
    search: Entity<InputState>,
    /// The language the search placeholder was set in.
    locale: &'static str,
    picker_open: bool,
    _subscriptions: Vec<Subscription>,
}

impl SocialTab {
    fn new(env: TabEnv, window: &mut Window, cx: &mut Context<Self>) -> Self {
        env.watch(cx);
        let prefs = env.prefs.clone();
        let minutes =
            fields::number_state(prefs.int("recentActionCooldownMinutes", cx), window, cx);
        let search = fields::text_state(
            &t("view.settings.social.hidden_feed.search_placeholder", cx),
            "",
            window,
            cx,
        );
        let subscriptions = vec![
            fields::on_commit(&minutes, window, cx, |this, text, window, cx| {
                this.save_minutes(&text, window, cx);
            }),
            fields::on_change(&search, window, cx, |_, _, _, cx| cx.notify()),
        ];
        Self {
            env,
            prefs,
            minutes,
            search,
            locale: vrcx_0_native_kit::i18n::current_locale(cx),
            picker_open: false,
            _subscriptions: subscriptions,
        }
    }

    /// `onRecentActionCooldownMinutesBlur`.
    /// Closes the picker and clears its search box.
    fn reset_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn save_minutes(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let value = normalize_minutes(text);
        self.prefs.set_int("recentActionCooldownMinutes", value, cx);
        self.minutes.update(cx, |input, cx| {
            input.set_value(value.to_string(), window, cx)
        });
    }

    fn interaction_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        let enabled = p.bool("recentActionCooldownEnabled", cx);
        let write = p.clone();
        let cooldown = Row::new(
            p,
            Some("social.interaction.recent-action-cooldown"),
            t(
                "view.settings.appearance.user_dialog.recent_action_cooldown",
                cx,
            ),
        )
        .description(t(
            "view.settings.appearance.user_dialog.recent_action_cooldown_description",
            cx,
        ))
        .control(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(Switch::new("social-cooldown-switch", enabled).on_change(
                    move |value, _, cx| write.set_bool("recentActionCooldownEnabled", value, cx),
                ))
                .when(enabled, |d| {
                    d.child(
                        NumberField::new("social-cooldown-minutes", &self.minutes)
                            .min(1.)
                            .max(MINUTES_PER_DAY as f64)
                            .step(1.)
                            .width(144.),
                    )
                }),
        );
        card(
            "social.interaction",
            t("view.settings.social.interaction.header", cx),
            cx,
        )
        .row(cooldown)
        .row(
            switch_row(
                p,
                "social.interaction.auto-decline-friend-requests",
                t(
                    "view.settings.social.interaction.auto_decline_friend_requests",
                    cx,
                ),
                "autoDeclineFriendRequests",
                cx,
            )
            .description(t(
                "view.settings.social.interaction.auto_decline_friend_requests_description",
                cx,
            )),
        )
        .row(
            select_row(
                p,
                "social.interaction.auto-decline-group-invites",
                t(
                    "view.settings.social.interaction.auto_decline_group_invites",
                    cx,
                ),
                options(GROUP_INVITE_AUTO_DECLINE_OPTIONS, cx),
                &p.string("autoDeclineGroupInvites", cx),
                {
                    let p = p.clone();
                    move |value, _, cx| {
                        p.set_string(
                            "autoDeclineGroupInvites",
                            normalize_group_invite_auto_decline(value),
                            cx,
                        )
                    }
                },
            )
            .description(t(
                "view.settings.social.interaction.auto_decline_group_invites_description",
                cx,
            ))
            .on_reset(reset_to(p, "autoDeclineGroupInvites")),
        )
        .into_any_element()
    }

    fn simple_cards(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = &self.prefs;
        let log = card(
            "social.friend-log",
            t("view.settings.appearance.friend_log.header", cx),
            cx,
        )
        .row(switch_row(
            p,
            "social.friend-log.hide-unfriends",
            t("view.settings.appearance.friend_log.hide_unfriends", cx),
            "hideUnfriends",
            cx,
        ))
        .into_any_element();
        let bios = card(
            "social.friend-bios",
            t("view.settings.social.friend_bios.header", cx),
            cx,
        )
        .row(
            switch_row(
                p,
                "social.friend-bios.keep-up-to-date",
                t("view.settings.social.friend_bios.keep_up_to_date", cx),
                "profileBioScanEnabled",
                cx,
            )
            .description(t("view.settings.social.friend_bios.description", cx)),
        )
        .into_any_element();
        vec![log, bios]
    }

    /// The hidden users and the picker (`social.hidden-feed.users`).
    fn hidden_users_row(&self, cx: &mut Context<Self>) -> Row {
        let pal = theme(cx).palette().clone();
        let session = self.env.session.clone();
        let hidden = feed_hidden_users(session.read(cx));
        let open = self.picker_open;

        let toggle = Button::new(
            "social-hidden-add",
            t("view.settings.social.hidden_feed.add", cx),
        )
        .variant(ButtonVariant::Outline)
        .icon_end("chevrons-up-down")
        .on_click(cx.listener(|this, _, window, cx| {
            this.picker_open = !this.picker_open;
            this.reset_picker(window, cx);
        }));

        let picker = open.then(|| {
            let query = self.search.read(cx).value().trim().to_lowercase();
            let s = self.env.session.read(cx);
            let mut options: Vec<(String, String)> = s
                .roster
                .friends
                .values()
                .filter(|f| f.id != s.user_id && !hidden.contains(&f.id))
                .map(|f| {
                    // `knownUserName(user) || unknown_friend`.
                    let name = f.shown_name().trim();
                    let name = if name.is_empty() {
                        t("view.settings.social.hidden_feed.unknown_friend", cx).to_string()
                    } else {
                        name.to_string()
                    };
                    (f.id.clone(), name)
                })
                .filter(|(id, name)| {
                    query.is_empty()
                        || crate::confusables::to_search_key(name)
                            .contains(&crate::confusables::to_search_key(&query))
                        || id.to_lowercase().contains(&query)
                })
                .collect();
            options.sort_by_key(|a| a.1.to_lowercase());
            options.truncate(PICKER_LIMIT);
            let empty = options.is_empty();
            let rows = options.into_iter().enumerate().map(|(ix, (id, name))| {
                let session = session.clone();
                div()
                    .id(("social-hidden-option", ix))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(radius_md())
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.get("accent")))
                    .text_size(px(text::SM))
                    .child(icon("user", 14., pal.get("muted-foreground")))
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        set_feed_hidden(&id, true, &session, cx);
                        this.picker_open = false;
                        this.reset_picker(window, cx);
                    }))
            });
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(8.))
                .rounded(radius_md())
                .border_1()
                .border_color(pal.get("border"))
                .child(TextInput::new(&self.search))
                .child(
                    ScrollArea::new("social-hidden-picker")
                        .max_h(px(288.))
                        .child(div().flex().flex_col().gap(px(2.)).children(rows))
                        .when(empty, |d| {
                            d.child(
                                div()
                                    .p(px(12.))
                                    .text_size(px(text::XS))
                                    .text_color(pal.get("muted-foreground"))
                                    .child(t("empty_state.search_no_results", cx)),
                            )
                        }),
                )
        });

        let list = if hidden.is_empty() {
            div()
                .px(px(12.))
                .py(px(8.))
                .rounded(radius_md())
                .border_1()
                .border_dashed()
                .border_color(pal.get("border"))
                .text_size(px(text::SM))
                .text_color(pal.get("muted-foreground"))
                .child(t("view.settings.social.hidden_feed.empty", cx))
        } else {
            let s = self.env.session.read(cx);
            let rows: Vec<AnyElement> = hidden
                .iter()
                .enumerate()
                .map(|(ix, id)| {
                    let name = s
                        .roster
                        .friends
                        .get(id)
                        .map(|f| f.shown_name().to_string())
                        .unwrap_or_else(|| id.clone());
                    let remove_id = id.clone();
                    let session = session.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .py(px(4.))
                        .child(icon("user", 14., pal.get("muted-foreground")))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(text::SM))
                                .child(name),
                        )
                        .child(
                            Button::new(("social-hidden-remove", ix), "")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::IconSm)
                                .icon("x")
                                .title(t("view.settings.social.hidden_feed.remove", cx))
                                .on_click(move |_, _, cx| {
                                    set_feed_hidden(&remove_id, false, &session, cx)
                                }),
                        )
                        .into_any_element()
                })
                .collect();
            div()
                .flex()
                .flex_col()
                .rounded(radius_md())
                .border_1()
                .border_color(pal.get("border"))
                .children(rows)
        };

        Row::new(
            &self.prefs,
            Some("social.hidden-feed.users"),
            t("view.settings.social.hidden_feed.add", cx),
        )
        .description(t("view.settings.social.hidden_feed.description", cx))
        .control_width(360.)
        .control(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.))
                .w_full()
                .child(toggle)
                .children(picker)
                .child(list),
        )
    }

    fn hidden_feed_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.prefs;
        card(
            "social.hidden-feed",
            t("view.settings.social.hidden_feed.header", cx),
            cx,
        )
        .row(self.hidden_users_row(cx))
        .row(
            switch_row(
                p,
                "social.hidden-feed.hide-all",
                t("view.settings.social.hidden_feed.hide_all", cx),
                "feedHiddenUsersHideAll",
                cx,
            )
            .description(t(
                "view.settings.social.hidden_feed.hide_all_description",
                cx,
            )),
        )
        .row(
            switch_row(
                p,
                "social.hidden-feed.hide-notifications",
                t("view.settings.social.hidden_feed.hide_notifications", cx),
                "feedHiddenUsersHideNotifications",
                cx,
            )
            .description(t(
                "view.settings.social.hidden_feed.hide_notifications_description",
                cx,
            )),
        )
        .row(
            switch_row(
                p,
                "social.hidden-feed.hide-private-location-changes",
                t(
                    "view.settings.social.hidden_feed.hide_private_location_changes",
                    cx,
                ),
                "hidePrivateFromFeed",
                cx,
            )
            .description(t(
                "view.settings.social.hidden_feed.hide_private_location_changes_description",
                cx,
            )),
        )
        .into_any_element()
    }

    /// `social.favorites.local-friend-groups`: a checkbox menu of the remote
    /// groups, then the local ones.
    fn favorites_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let selected = selected_groups(&self.prefs, cx);
        let groups: Vec<(String, String)> = self.env.session.read(cx).favorite_group_items.clone();
        let placeholder = t("view.settings.general.favorites.group_placeholder", cx);
        let label_text: SharedString = {
            let names: Vec<&str> = groups
                .iter()
                .filter(|(key, _)| selected.contains(key))
                .map(|(_, label)| label.as_str())
                .collect();
            if names.is_empty() {
                placeholder.clone()
            } else {
                clip_label(&names.join(", "), 28).into()
            }
        };
        let mut menu = DropdownMenu::new(
            "social-favorites-menu",
            Button::new("social-favorites-trigger", label_text)
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .icon_end("chevron-down"),
        )
        .width(224.);
        if groups.is_empty() {
            menu = menu.entry(MenuItem::new(placeholder).disabled(true));
        }
        let (remote, local): (Vec<_>, Vec<_>) = groups
            .iter()
            .partition(|(key, _)| !key.starts_with("local:"));
        let first_local = remote.len();
        let has_both = first_local > 0 && !local.is_empty();
        for (ix, (key, label)) in remote.into_iter().chain(local).enumerate() {
            if has_both && ix == first_local {
                menu = menu.separator();
            }
            let checked = selected.contains(key);
            let key = key.clone();
            let session = self.env.session.clone();
            let current = selected.clone();
            menu = menu.entry(MenuItem::new(label.clone()).checked(checked).on_select(
                move |_, cx| {
                    // `toggleLocalFavoriteFriendsGroup`.
                    let mut next = current.clone();
                    if checked {
                        next.retain(|g| *g != key);
                    } else if !next.contains(&key) {
                        next.push(key.clone());
                    }
                    write_groups(&session, next, cx);
                },
            ));
        }
        card(
            "social.favorites",
            t("view.settings.social.favorites.header", cx),
            cx,
        )
        .row(
            Row::new(
                &self.prefs,
                Some("social.favorites.local-friend-groups"),
                t("view.settings.general.favorites.header", cx),
            )
            .description(t("view.settings.general.favorites.header_tooltip", cx))
            .control(menu),
        )
        .into_any_element()
    }
}

/// Saves `localFavoriteFriendsGroups` and patches the preferences.
fn write_groups(session: &Entity<crate::session::Session>, groups: Vec<String>, cx: &mut App) {
    let text = serde_json::to_string(&groups).unwrap_or_else(|_| "[]".into());
    session.update(cx, |s, cx| {
        s.set_config(vec![("localFavoriteFriendsGroups", text)], cx);
        if let Some(o) = s.preferences.as_object_mut() {
            o.insert(
                "localFavoriteFriendsGroups".into(),
                Value::Array(groups.into_iter().map(Value::String).collect()),
            );
        }
        cx.notify();
    });
}

impl Render for SocialTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if fields::locale_changed(&mut self.locale, cx) {
            let text = t("view.settings.social.hidden_feed.search_placeholder", cx);
            self.search
                .update(cx, |s, cx| s.set_placeholder(text, window, cx));
        }
        let mut cards = vec![self.interaction_card(cx)];
        cards.extend(self.simple_cards(cx));
        cards.push(self.hidden_feed_card(cx));
        cards.push(self.favorites_card(cx));
        tab_page("settings-social", cards)
    }
}
