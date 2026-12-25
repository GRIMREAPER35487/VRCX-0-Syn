//! The instance history dialog (`InstanceHistoryDialog.tsx` as
//! `PreviousInstancesDialogHost` shows it), opened by
//! `useLocationPreviousInstancesDialog`:
//!
//! - `showPreviousInstances`: every recorded visit of the location's world
//!   (`getPreviousInstancesByWorldId`), the current instance first, in
//!   `DialogInstanceHistoryList` (`variant="world"`): a search, the newest
//!   50 rows, each opening its details, with the launch / invite buttons
//!   and a menu to copy the instance id or delete the visit.
//! - `showExactPreviousInstanceInfo`: `detailsOnly`, the instance's
//!   `PreviousInstanceDetailsPanel` alone.
//!
//! It opens on the app's dialog stack ([`super::host`]) as a popover
//! dialog; the delete confirmation (`modalStore.confirm`) is the app's
//! `entity::modal::confirm`, which draws above it.

mod chart;
pub(crate) mod details;
pub(crate) mod rows;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, FontWeight, MouseButton, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use serde_json::Value;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{
    format_date_filter, format_date_time, DateFilter, DateOptions, DatePrefs, MonthStyle, Numeric,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::layout::{Empty, ScrollArea};
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, DropdownMenu, MenuItem};
use vrcx_0_native_kit::page::{toolbar_search_state, toolbar_status, ToolbarSearch};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_md, text, text_features, theme};

use self::details::DetailsPanel;
use self::rows::{
    format_count, matches_search, sort_by_date_desc, survives_delete, with_current, InstanceRow,
    Memo, Tracked,
};
use crate::entity::actions::{self, copy_text, toast};
use crate::entity::instance::{InstanceActionBar, InstanceTarget};
use crate::entity::location::{
    access_label, location_text, region_badge, resolve_region, Location,
};
use crate::entity::modal::Confirm;
use crate::entity::text::date_prefs;
use crate::entity::AppSession;
use crate::names::Lookup;
use crate::revisions::{self, Seen, Topic};
use crate::roster::Place;
use crate::session::Session;

/// `sm:max-w-[min(92vw,72rem)]`.
const DIALOG_MAX_WIDTH: f32 = 1152.;
/// The instance history dialog's id on the dialog stack.
const DIALOG_ID: &str = "instance-history-dialog";
/// `max-h-[33rem]`: the visit list.
const LIST_MAX_HEIGHT: f32 = 528.;
/// The list's columns: `grid-cols-[9rem_minmax(0,1fr)_8rem_auto_auto]`.
const DATE_W: f32 = 144.;
const CREATOR_W: f32 = 128.;
const TIME_W: f32 = 64.;
const ACTIONS_W: f32 = 96.;
const COLUMN_GAP: f32 = 12.;
/// `DATA_TABLE_EMPTY_VALUE`.
const EMPTY_VALUE: &str = "\u{2014}";

/// `ROW_DATE_FORMAT`.
const ROW_DATE_FORMAT: DateOptions = DateOptions::new()
    .year(Numeric::Numeric)
    .month(MonthStyle::TwoDigit)
    .day(Numeric::TwoDigit)
    .hour(Numeric::TwoDigit)
    .minute(Numeric::TwoDigit);

type Action = Rc<dyn Fn(&mut Window, &mut App)>;

/// `text-xs` (13px in VRCX-0).
fn text_xs<E: Styled>(el: E) -> E {
    el.text_size(px(text::XS)).line_height(px(text::XS_LINE))
}

thread_local! {
    /// `previousInstancesLoading`: one history load at a time.
    static LOADING: Cell<bool> = const { Cell::new(false) };
}

/// The `previous_instances` hook: `(location, world name, exact)`.
pub fn open(
    (location, world_name, exact): (String, String, bool),
    window: &mut Window,
    cx: &mut App,
) {
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    let location = location.trim().to_string();
    let place = Place::parse(&location);
    if exact {
        show_exact_instance_info(&session, location, place, world_name, window, cx);
    } else {
        show_previous_instances(&session, location, place, world_name, window, cx);
    }
}

/// `showExactPreviousInstanceInfo`.
fn show_exact_instance_info(
    session: &Entity<Session>,
    location: String,
    place: Place,
    world_name: String,
    window: &mut Window,
    cx: &mut App,
) {
    if location.is_empty() {
        return;
    }
    let world_name = shown_world_name(&world_name, &place.world_id);
    let row = InstanceRow {
        location,
        world_id: place.world_id,
        world_name,
        ..InstanceRow::default()
    };
    show(
        session,
        "Instance Details".into(),
        vec![row],
        None,
        window,
        cx,
    );
}

/// `showPreviousInstances`: the world's recorded visits, then the dialog.
fn show_previous_instances(
    session: &Entity<Session>,
    location: String,
    place: Place,
    world_name: String,
    window: &mut Window,
    cx: &mut App,
) {
    if place.world_id.is_empty() || LOADING.with(Cell::get) {
        return;
    }
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    LOADING.with(|l| l.set(true));
    let session = session.clone();
    let world_id = place.world_id;
    window
        .spawn(cx, async move |cx| {
            let lookup = world_id.clone();
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .previous_instances_by_world_id(lookup)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err(String::new()));
            LOADING.with(|l| l.set(false));
            let _ = cx.update(|window, cx| match result {
                Ok(visits) => {
                    let shown = shown_world_name(&world_name, &world_id);
                    let current = (!location.is_empty()).then(|| InstanceRow {
                        location: location.clone(),
                        world_id: world_id.clone(),
                        world_name: shown.clone(),
                        ..InstanceRow::default()
                    });
                    let rows = with_current(current, visits.into_iter().map(Into::into).collect());
                    let title = format!("Instance History - {shown}");
                    show(&session, title, rows, Some(world_id), window, cx);
                }
                Err(error) => {
                    let title = error_title(
                        error,
                        "component.location.toast.failed_to_load_instance_history",
                        cx,
                    );
                    toast(ToastKind::Error, title, cx);
                }
            });
        })
        .detach();
}

/// The world name, or its id when the name is blank.
fn shown_world_name(world_name: &str, world_id: &str) -> String {
    if world_name.trim().is_empty() {
        world_id.to_string()
    } else {
        world_name.to_string()
    }
}

/// A backend error as a toast title, the localized `fallback` when blank.
fn error_title(error: String, fallback: &str, cx: &App) -> SharedString {
    if error.trim().is_empty() {
        t(fallback, cx)
    } else {
        error.into()
    }
}

/// `showPreviousInstancesDialog({ title, rows, detailsOnly })`.
fn show(
    session: &Entity<Session>,
    title: String,
    rows: Vec<InstanceRow>,
    // `None`: the one row's details only.
    world_id: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let session = session.clone();
    let view = cx.new(|cx| {
        let details_only = world_id.is_none();
        let mut view = InstanceHistory::new(session, title, rows, details_only, window, cx);
        view.world_id = world_id.unwrap_or_default();
        view
    });
    super::host::open(
        DIALOG_ID,
        view,
        super::host::DialogSpec::popover(|viewport| {
            let vw = f32::from(viewport.width);
            (vw * 0.92).min(DIALOG_MAX_WIDTH).min(vw - 32.)
        }),
        window,
        cx,
    );
}

/// `DialogHeader`: the title over its muted description.
fn dialog_header(title: SharedString, description: String, cx: &App) -> gpui::Div {
    let p = theme(cx).palette();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .pr(px(24.))
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
        .child(
            div()
                .text_size(px(text::BASE))
                .line_height(px(text::BASE))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(
            div()
                .text_color(p.get("muted-foreground"))
                .child(description),
        )
}

// ---------------------------------------------------------------- Names

/// `rowDisplayedSearchText`: the date as shown, the creator's name and
/// the group's. Only names already known: a search asks for none.
pub(crate) fn displayed_text(
    row: &InstanceRow,
    session: &Entity<Session>,
    users: &UserNames,
    cx: &App,
) -> String {
    let prefs = date_prefs(session.read(cx));
    let date = format_date_time(row.created_at.as_str(), &ROW_DATE_FORMAT, &prefs, None, "");
    let owner = row.owner_user_id();
    let owner_name = if owner.is_empty() {
        String::new()
    } else {
        users.known(&owner, session, cx).unwrap_or_default()
    };
    let group = row.owner_group_id();
    let group_name = if group.is_empty() {
        String::new()
    } else {
        session
            .read(cx)
            .names
            .known_group(&group)
            .unwrap_or_default()
    };
    [date, owner_name, group_name]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Instance creators' and players' names (`useKnownUserFacts`, then
/// `getUserProfile` for the rest): friends and you from the session, the
/// others fetched once each. Cheap to clone (shared).
#[derive(Clone, Default)]
pub struct UserNames(Rc<RefCell<HashMap<String, Lookup>>>);

impl UserNames {
    /// The display name if it is already known; never asks for it.
    pub fn known(&self, user_id: &str, session: &Entity<Session>, cx: &App) -> Option<String> {
        if user_id.is_empty() {
            return None;
        }
        let s = session.read(cx);
        if s.user_id.as_ref() == user_id {
            if let Some(name) = s
                .current_user
                .get("displayName")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
            {
                return Some(name.to_string());
            }
        }
        if let Some(friend) = s.roster.friends.get(user_id) {
            if !friend.display_name.is_empty() {
                return Some(friend.display_name.clone());
            }
        }
        match self.0.borrow().get(user_id) {
            Some(Lookup::Known(name)) => Some(name.clone()),
            _ => None,
        }
    }

    /// The user's display name once known; the first call starts the fetch.
    pub fn name(&self, user_id: &str, session: &Entity<Session>, cx: &mut App) -> Option<String> {
        if user_id.is_empty() {
            return None;
        }
        if let Some(name) = self.known(user_id, session, cx) {
            return Some(name);
        }
        if self.0.borrow().contains_key(user_id) {
            return None;
        }
        self.0
            .borrow_mut()
            .insert(user_id.to_string(), Lookup::Pending);
        let backend = session.read(cx).backend.clone()?;
        let (cache, weak, id) = (self.0.clone(), session.downgrade(), user_id.to_string());
        cx.spawn(async move |cx| {
            let lookup = id.clone();
            let name = backend
                .call_async(move |h| async move {
                    let response = h
                        .get_user_via_cache(lookup, false, false, None)
                        .await
                        .ok()?;
                    let json: Value = serde_json::from_str(&response.data).ok()?;
                    ["displayName", "username", "name"]
                        .iter()
                        .find_map(|k| json.get(*k).and_then(Value::as_str))
                        .filter(|n| !n.is_empty())
                        .map(str::to_string)
                })
                .await
                .flatten();
            cache.borrow_mut().insert(
                id,
                match name {
                    Some(name) => Lookup::Known(name),
                    None => Lookup::Missing,
                },
            );
            let _ = weak.update(cx, |_, cx| cx.notify());
        })
        .detach();
        None
    }
}

/// `InstanceCreatorCell`: the owning user (or group, for a group instance)
/// as a link to their dialog, `—` when there is none.
fn creator_cell(
    id: SharedString,
    row: &InstanceRow,
    session: &Entity<Session>,
    users: &UserNames,
    cx: &mut App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let user_id = row.owner_user_id();
    let group_id = row.owner_group_id();
    let (name, open): (String, Action) = if user_id.is_empty() && !group_id.is_empty() {
        let names = session.read(cx).names.clone();
        let name = [
            row.group_name.clone(),
            names.group(&group_id, session, cx).unwrap_or_default(),
            group_id.clone(),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_default();
        let target = (group_id, name.clone());
        (
            name,
            Rc::new(move |window, cx| actions::open_group(target.clone(), window, cx)),
        )
    } else if user_id.is_empty() {
        return div()
            .text_color(p.get("content-tertiary"))
            .child(EMPTY_VALUE)
            .into_any_element();
    } else {
        let name = users
            .name(&user_id, session, cx)
            .unwrap_or_else(|| user_id.clone());
        let target = (user_id, name.clone());
        (
            name,
            Rc::new(move |window, cx| actions::open_user(target.clone(), window, cx)),
        )
    };
    div()
        .id(id)
        .max_w_full()
        .min_w_0()
        .truncate()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            open(window, cx)
        })
        .child(name)
        .into_any_element()
}

/// `PreviousInstanceWorldLocation` with `showWorldName={false}` and
/// `showOwner={false}` (`InstanceLocationSummary`, not interactive): the
/// region, the access type and instance name, the group and strict lock.
fn instance_summary(row: &InstanceRow, session: &Entity<Session>, cx: &mut App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let place = row.place();
    if row.location().is_empty() {
        return div().child("-").into_any_element();
    }
    if place.is_offline || place.is_private || (place.is_traveling && place.world_id.is_empty()) {
        let key = if place.is_offline {
            "location.offline"
        } else if place.is_private {
            "location.private"
        } else {
            "location.traveling"
        };
        return div().truncate().child(t(key, cx)).into_any_element();
    }
    if !place.is_real_instance && place.tag.is_empty() {
        return div().child(EMPTY_VALUE).into_any_element();
    }
    let current_user = session.read(cx).user_id.to_string();
    let unlocked = !current_user.is_empty() && current_user == place.user_id;
    let access = access_label(&place.access_type_name, cx);
    let label = if !access.is_empty() {
        access
    } else if !place.access_type_name.is_empty() {
        place.access_type_name.clone()
    } else {
        EMPTY_VALUE.to_string()
    };
    let label = if place.instance_name.is_empty() {
        label
    } else {
        format!("{label} #{}", place.instance_name)
    };
    let group_name = if place.group_id.is_empty() {
        String::new()
    } else if !row.group_name.is_empty() {
        row.group_name.clone()
    } else {
        let names = session.read(cx).names.clone();
        match names.group_lookup(&place.group_id, session, cx) {
            Lookup::Known(name) => name,
            Lookup::Pending => String::new(),
            Lookup::Missing => place.group_id.clone(),
        }
    };
    let muted = p.get("muted-foreground");
    div()
        .flex()
        .items_center()
        .min_w_0()
        .children(region_badge(&resolve_region(&place), &p))
        .when(unlocked, |el| {
            el.child(
                vrcx_0_native_kit::components::icon("unlock", 16., p.get("foreground"))
                    .flex_none()
                    .mr(px(6.)),
            )
        })
        .child(div().min_w_0().truncate().child(label))
        .when(!group_name.is_empty(), |el| {
            el.child(
                div()
                    .ml(px(2.))
                    .min_w_0()
                    .truncate()
                    .child(format!("({group_name})")),
            )
        })
        .when(place.strict, |el| {
            el.child(
                vrcx_0_native_kit::components::icon("lock", 16., muted)
                    .flex_none()
                    .ml(px(6.)),
            )
        })
        .into_any_element()
}

/// `instanceDetailsSummary`: the place, instance name, region and group,
/// or the date.
pub fn instance_details_summary(row: &InstanceRow, session: &Session, cx: &App) -> String {
    let place = row.place();
    let world_name = if row.world_name.is_empty() {
        place.world_id.clone()
    } else {
        row.world_name.clone()
    };
    let access = if place.instance_id.is_empty() {
        String::new()
    } else {
        access_label(&place.access_type_name, cx)
    };
    let text = location_text(
        &place,
        &world_name,
        &world_name,
        &access,
        &t("location.offline", cx),
        &t("location.private", cx),
        &t("location.traveling", cx),
    );
    let parts: Vec<String> = [
        if text.is_empty() { world_name } else { text },
        if place.instance_name.is_empty() {
            String::new()
        } else {
            format!("#{}", place.instance_name)
        },
        resolve_region(&place).to_uppercase(),
        if row.group_name.is_empty() {
            String::new()
        } else {
            format!("({})", row.group_name)
        },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect();
    if !parts.is_empty() {
        return parts.join(" \u{b7} ");
    }
    if row.created_at.is_empty() {
        return t("dialog.previous_instances.description.instance_details", cx).to_string();
    }
    match format_date_filter(
        row.created_at.as_str(),
        DateFilter::Long,
        &date_prefs(session),
    ) {
        text if text == "-" => {
            t("dialog.previous_instances.description.instance_details", cx).to_string()
        }
        text => text,
    }
}

// ---------------------------------------------------------------- Search

/// Everything the matches of a search are built from.
#[derive(PartialEq)]
struct SearchKey {
    rows_rev: u64,
    query: String,
    prefs: DatePrefs,
    /// The creators' and groups' names as known now, in [`name_ids`] order.
    owners: Vec<Option<String>>,
    groups: Vec<Option<String>>,
}

/// The rows' creator ids and group ids, each once, in row order.
fn name_ids(rows: &[InstanceRow]) -> (Vec<String>, Vec<String>) {
    let mut seen = HashSet::new();
    let (mut owners, mut groups) = (Vec::new(), Vec::new());
    for row in rows {
        let place = row.place();
        if !place.user_id.is_empty() && seen.insert(place.user_id.clone()) {
            owners.push(place.user_id);
        }
        if !place.group_id.is_empty() && seen.insert(place.group_id.clone()) {
            groups.push(place.group_id);
        }
    }
    (owners, groups)
}

// ---------------------------------------------------------------- Dialog

/// `InstanceHistoryDialog` holding `DialogInstanceHistoryList`.
pub struct InstanceHistory {
    session: Entity<Session>,
    title: String,
    details_only: bool,
    rows: Tracked<InstanceRow>,
    /// The rows newest first, their creator and group ids, and the last
    /// search's matches.
    sorted: Memo<u64, Vec<InstanceRow>>,
    ids: Memo<u64, (Vec<String>, Vec<String>)>,
    found: Memo<SearchKey, Vec<InstanceRow>>,
    search: Entity<InputState>,
    query: String,
    /// The row whose details are open, and their panel.
    detail: Option<(InstanceRow, Entity<DetailsPanel>)>,
    users: UserNames,
    /// Drawn inside another dialog's tab (the world dialog's Visit
    /// history): the list or details only, no header or height cap.
    embedded: bool,
    /// `variant="group"`: the location column is the world, as a static
    /// `Location`.
    group_variant: bool,
    /// The world whose visits are listed, to load them again even when there
    /// were none. Empty for one instance's details and in a tab, whose
    /// dialog passes new visits to [`Self::set_visits`].
    world_id: String,
    /// Records deleted or imported.
    log_seen: Seen,
    _subscriptions: Vec<Subscription>,
}

impl InstanceHistory {
    /// The list for a tab inside another dialog (`WorldDialogTabPanels`'
    /// `visit-history`, `DialogInstanceHistoryList variant="world"`).
    pub(crate) fn embedded(
        session: Entity<Session>,
        visits: Vec<vrcx_0_contracts::game_log::GameLogPreviousInstanceWorldOutput>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let rows = visits.into_iter().map(InstanceRow::from).collect();
        cx.new(|cx| {
            let mut this = Self::new(session, String::new(), rows, false, window, cx);
            this.embedded = true;
            this
        })
    }

    /// The list for the group dialog's `instance-history` tab
    /// (`DialogInstanceHistoryList variant="group"`).
    pub(crate) fn embedded_group(
        session: Entity<Session>,
        visits: Vec<vrcx_0_contracts::game_log::GameLogPreviousInstanceGroupOutput>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let rows = visits.into_iter().map(InstanceRow::from).collect();
        cx.new(|cx| {
            let mut this = Self::new(session, String::new(), rows, false, window, cx);
            this.embedded = true;
            this.group_variant = true;
            this
        })
    }

    fn new(
        session: Entity<Session>,
        title: String,
        rows: Vec<InstanceRow>,
        details_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t("dialog.previous_instances.search_placeholder", cx).to_string();
        let search = toolbar_search_state(Some(&placeholder), window, cx);
        let subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(&search, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        ];
        let users = UserNames::default();
        let detail = if details_only {
            rows.first().map(|row| {
                let panel = cx.new(|cx| {
                    DetailsPanel::new(session.clone(), users.clone(), row.clone(), false, None, cx)
                });
                (row.clone(), panel)
            })
        } else {
            None
        };
        Self {
            session,
            title,
            details_only,
            rows: rows.into(),
            sorted: Memo::default(),
            ids: Memo::default(),
            found: Memo::default(),
            search,
            query: String::new(),
            detail,
            users,
            embedded: false,
            group_variant: false,
            world_id: String::new(),
            log_seen: Seen::new(Topic::GameLog),
            _subscriptions: subscriptions,
        }
    }

    /// `openDetails`.
    fn open_details(&mut self, row: InstanceRow, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let back: Action = Rc::new(move |_, cx| {
            let _ = this.update(cx, |s, cx| {
                s.detail = None;
                cx.notify();
            });
        });
        let (session, users) = (self.session.clone(), self.users.clone());
        let panel_row = row.clone();
        let panel = cx.new(|cx| DetailsPanel::new(session, users, panel_row, true, Some(back), cx));
        self.detail = Some((row, panel));
        cx.notify();
    }

    /// The dialog's title and description.
    fn header(&self, cx: &App) -> (SharedString, String) {
        if self.details_only {
            let description = match &self.detail {
                Some((row, _)) => instance_details_summary(row, self.session.read(cx), cx),
                None => t("dialog.previous_instances.description.instance_details", cx).to_string(),
            };
            return (t("dialog.previous_instances.info", cx), description);
        }
        (
            self.title.clone().into(),
            t_with(
                "dialog.previous_instances.label.recorded_instance_visits_count",
                &[("count", format_count(self.rows.len()))],
                cx,
            )
            .to_string(),
        )
    }

    /// `deleteRow`: confirm, then `deleteGameLogInstanceByInstanceId`.
    fn delete_row(this: &Entity<Self>, row: InstanceRow, window: &mut Window, cx: &mut App) {
        let location = row.location();
        if location.is_empty() {
            return;
        }
        let options = Confirm {
            details: String::new(),
            title: t(
                "dialog.previous_instances_table.modal.delete_instance_record",
                cx,
            )
            .to_string(),
            description: location.clone(),
            confirm_text: t("common.actions.delete", cx).to_string(),
            cancel_text: t("common.actions.cancel", cx).to_string(),
            destructive: true,
        };
        let this = this.clone();
        crate::entity::modal::confirm(
            options,
            move |ok, _, cx| {
                if !ok {
                    return;
                }
                let Some(backend) = this.read(cx).session.read(cx).backend.clone() else {
                    return;
                };
                let (this, row, location) = (this.clone(), row.clone(), location);
                cx.spawn(async move |cx| {
                    let deleted = location.clone();
                    let result = backend
                        .call(move |h| {
                            h.local_data()
                                .game_log_instance_delete_by_location(deleted)
                                .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|| Err(String::new()));
                    cx.update(|cx| match result {
                        Ok(_) => {
                            this.update(cx, |s, cx| {
                                s.rows.retain(|r| survives_delete(r, &row, &location));
                                if s.detail.as_ref().is_some_and(|(r, _)| !s.rows.contains(r)) {
                                    s.detail = None;
                                }
                                revisions::bump(Topic::GameLog, cx);
                                s.log_seen.mark();
                                cx.notify();
                            });
                            toast(
                                ToastKind::Success,
                                t("dialog.previous_instances.success.instance_record_deleted", cx),
                                cx,
                            );
                        }
                        Err(error) => {
                            let title = error_title(
                                error,
                                "dialog.previous_instances_table.toast.failed_to_delete_instance_record",
                                cx,
                            );
                            toast(ToastKind::Error, title, cx);
                        }
                    });
                })
                .detach();
            },
            window,
            cx,
        );
    }

    /// Records were deleted or imported elsewhere: the world's visits again.
    fn reload(&mut self, cx: &mut Context<Self>) {
        let id = self.world_id.clone();
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        if id.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .previous_instances_by_world_id(id)
                        .map_err(|e| e.to_string())
                })
                .await;
            let Some(Ok(visits)) = result else {
                return;
            };
            let _ = this.update(cx, |s, cx| s.set_visits(visits, cx));
        })
        .detach();
    }

    /// Shows these visits, keeping the search text and, while its visit is
    /// still there, the open details.
    pub(crate) fn set_visits<V: Into<InstanceRow>>(
        &mut self,
        visits: Vec<V>,
        cx: &mut Context<Self>,
    ) {
        // The instance the popover was opened on stays on top.
        let current = (!self.embedded)
            .then(|| self.rows.iter().find(|r| r.created_at.is_empty()).cloned())
            .flatten();
        self.rows.set(with_current(
            current,
            visits.into_iter().map(Into::into).collect(),
        ));
        if self
            .detail
            .as_ref()
            .is_some_and(|(row, _)| !self.rows.contains(row))
        {
            self.detail = None;
        }
        cx.notify();
    }

    /// One `InstanceHistoryListRow`.
    fn list_row(&self, index: usize, row: &InstanceRow, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let key = row.key(index);
        let id = |part: &str| SharedString::from(format!("ih-{part}-{key}"));
        let location = row.location();
        let prefs = date_prefs(self.session.read(cx));
        let date = format_date_time(row.created_at.as_str(), &ROW_DATE_FORMAT, &prefs, None, "");
        let date = if date.is_empty() {
            "-".to_string()
        } else {
            date
        };
        let long = vrcx_0_native_kit::dates::format_date_filter_or_fallback(
            row.created_at.as_str(),
            DateFilter::Long,
            &prefs,
            "-",
            "-",
        );
        let this = cx.entity();
        let open_row = row.clone();
        let copy_location = location.clone();
        let delete_row = row.clone();
        let more_label = t("dialog.previous_instances.action.more_actions", cx);
        let more = DropdownMenu::new(
            id("more"),
            Button::new(id("more-trigger"), "")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::IconXsMd)
                .icon("more-horizontal"),
        )
        .align(Align::End)
        .entry(
            MenuItem::new(t("dialog.previous_instances.action.copy_instance_id", cx))
                .icon("copy")
                .disabled(location.is_empty())
                .on_select(move |_, cx| {
                    if copy_location.is_empty() {
                        return;
                    }
                    copy_text(
                        &copy_location,
                        t("dialog.previous_instances.success.instance_id_copied", cx),
                        cx,
                    );
                }),
        )
        .separator()
        .entry(
            MenuItem::new(t("common.actions.delete", cx))
                .icon("trash-2")
                .destructive()
                .disabled(location.is_empty())
                .on_select(move |window, cx| {
                    InstanceHistory::delete_row(&this, delete_row.clone(), window, cx)
                }),
        );
        let target = InstanceTarget {
            world_name: row.world_name.clone(),
            ..InstanceTarget::new(location.clone())
        };
        let creator = creator_cell(id("creator"), row, &self.session, &self.users, cx);
        let summary = if self.group_variant {
            // `StaticLocation` (`showGroupLink={false}`, no tooltip).
            Location::new(id("location"), location, &self.session)
                .hint(row.world_name.clone())
                .link(false)
                .group_link(false)
                .disable_tooltip()
                .into_any_element()
        } else {
            instance_summary(row, &self.session, cx)
        };
        let tnum = text_features(&["tnum"]);
        text_xs(div())
            .id(id("row"))
            .flex()
            .items_center()
            .gap(px(COLUMN_GAP))
            .min_h(px(36.))
            .px(px(8.))
            .rounded(radius_md())
            .cursor_pointer()
            .hover(|s| s.bg(p.get("state-hover-surface")))
            .on_click(cx.listener(move |this, _, _, cx| this.open_details(open_row.clone(), cx)))
            .child(
                div()
                    .id(id("date"))
                    .w(px(DATE_W))
                    .flex_none()
                    .truncate()
                    .text_color(p.get("muted-foreground"))
                    .font_features(tnum.clone())
                    .tooltip(vrcx_0_native_kit::components::title_tip(long))
                    .child(date),
            )
            .child(div().flex_1().min_w_0().child(summary))
            .child(
                div()
                    .w(px(CREATOR_W))
                    .flex_none()
                    .min_w_0()
                    .flex()
                    .child(creator),
            )
            .child(
                div()
                    .w(px(TIME_W))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .whitespace_nowrap()
                    .font_features(tnum)
                    .child(row.duration()),
            )
            .child(
                div()
                    .w(px(ACTIONS_W))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(2.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        InstanceActionBar::new(id("bar"), target)
                            .show_refresh(false)
                            .show_info(false),
                    )
                    .child(hint_tooltip(id("more-tip"), more, more_label)),
            )
            .into_any_element()
    }

    /// The rows matching `query`, newest first.
    fn matched(&mut self, query: &str, cx: &mut Context<Self>) -> Rc<Vec<InstanceRow>> {
        let rows_rev = self.rows.rev();
        let sorted = self.sorted.get(rows_rev, |_| {
            let mut rows = self.rows.to_vec();
            sort_by_date_desc(&mut rows);
            rows
        });
        if query.is_empty() {
            return sorted;
        }
        // Looked up on every draw, so a name that arrives or changes makes a
        // new key. Nothing is fetched here: one search could ask for hundreds.
        let ids = self.ids.get(rows_rev, |_| name_ids(&self.rows));
        let mut owners = Vec::with_capacity(ids.0.len());
        for id in &ids.0 {
            owners.push(self.users.known(id, &self.session, cx));
        }
        let names = self.session.read(cx).names.clone();
        let mut groups = Vec::with_capacity(ids.1.len());
        for id in &ids.1 {
            groups.push(names.known_group(id));
        }
        let key = SearchKey {
            rows_rev,
            query: query.to_string(),
            prefs: date_prefs(self.session.read(cx)),
            owners,
            groups,
        };
        let (session, users) = (&self.session, &self.users);
        self.found.get(key, |key| {
            sorted
                .iter()
                .filter(|row| {
                    let displayed = displayed_text(row, session, users, cx);
                    matches_search(row, &key.query, &displayed)
                })
                .cloned()
                .collect()
        })
    }

    /// `DialogInstanceHistoryList`.
    fn list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = theme(cx).palette().clone();
        let query = self.query.trim().to_string();
        let matched = self.matched(&query, cx);
        let capped = matched.len() > rows::LIMIT;
        let status = if query.is_empty() {
            String::new()
        } else {
            format!("{}/{}", matched.len(), self.rows.len())
        };
        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .mr_auto()
                    .font_features(text_features(&["tnum"]))
                    .child(toolbar_status(status, cx)),
            )
            .child(ToolbarSearch::new("ih-search", &self.search));
        let body: AnyElement = if matched.is_empty() {
            Empty::new(t("dialog.previous_instances.empty.no_instance_records", cx))
                .description(if query.is_empty() {
                    SharedString::default()
                } else {
                    t("empty_state.search_no_results", cx)
                })
                .bordered()
                .min_h(px(160.))
                .into_any_element()
        } else {
            let header = text_xs(div())
                .flex()
                .flex_none()
                .items_center()
                .gap(px(COLUMN_GAP))
                .h(px(32.))
                .px(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.get("muted-foreground"))
                .child(
                    div()
                        .w(px(DATE_W))
                        .flex_none()
                        .truncate()
                        .child(t("table.previous_instances.date", cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(if self.group_variant {
                            t("table.previous_instances.world", cx)
                        } else {
                            t("table.previous_instances.instance_name", cx)
                        }),
                )
                .child(
                    div()
                        .w(px(CREATOR_W))
                        .flex_none()
                        .truncate()
                        .child(t("table.previous_instances.instance_creator", cx)),
                )
                .child(
                    div()
                        .w(px(TIME_W))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .whitespace_nowrap()
                        .child(t("table.previous_instances.time", cx)),
                )
                .child(div().w(px(ACTIONS_W)).flex_none());
            let row_count = matched.len().min(rows::LIMIT);
            let this = cx.entity();
            let rows = crate::dialogs::group::windowed_rows(
                "ih-list",
                row_count,
                36.,
                move |i, _, cx| this.update(cx, |view, cx| view.list_row(i, &matched[i], cx)),
                window,
                cx,
            );
            // Header, rows and the `pb-1` / border.
            let height = (32. + row_count as f32 * 36. + 6.).min(LIST_MAX_HEIGHT);
            div()
                .flex()
                .flex_col()
                .h(px(height))
                .min_h_0()
                .border_1()
                .border_color(p.get("border"))
                .rounded(radius_md())
                .child(header)
                .child(
                    ScrollArea::new("ih-rows")
                        .flex_1()
                        .min_h_0()
                        .child(div().px(px(4.)).pb(px(4.)).child(rows)),
                )
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .min_h_0()
            .child(toolbar)
            .child(body)
            .when(capped, |el| {
                el.child(
                    text_xs(div())
                        .text_center()
                        .text_color(p.get("muted-foreground"))
                        .child(t_with(
                            "dialog.previous_instances.label.showing_recent_count",
                            &[("count", rows::LIMIT.to_string())],
                            cx,
                        )),
                )
            })
            .into_any_element()
    }
}

impl Render for InstanceHistory {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.log_seen.changed() {
            self.reload(cx);
        }
        let (title, description) = self.header(cx);
        // `max-h-[90vh]`, less the dialog's padding and header.
        let body_max = (css(window.viewport_size().height) * 0.9 - 32. - 72.).max(240.);
        let body: AnyElement = match &self.detail {
            Some((_, panel)) => {
                panel.update(cx, |p, _| p.set_max_height(body_max));
                panel.clone().into_any_element()
            }
            None => self.list(window, cx),
        };
        if self.embedded {
            return div().flex().flex_col().w_full().min_w_0().child(body);
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .min_w_0()
            .text_size(px(text::SM))
            .line_height(px(text::SM_LINE))
            .child(dialog_header(title, description, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .max_h(px(body_max))
                    .child(body),
            )
    }
}
