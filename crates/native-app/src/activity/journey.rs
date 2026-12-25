//! The Journey (`ActivityJourneyView.tsx`, `useActivityJourney.ts`): a
//! timeline of the days' visits, each with its world, the friends and
//! strangers met there and the screenshots taken during it. Days are read
//! first, then seven days of visits at a time as the list is scrolled.

use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;
use vrcx_0_native_kit::smooth_scroll::SmoothScroll;

use gpui::{div, prelude::*, AnyElement, App, Context, FontWeight, Hsla, SharedString, Window};
use vrcx_0_contracts::activity_page::ActivityJourneyDaysInput;
use vrcx_0_contracts::activity_page::{ActivityJourneyDayInput, ActivityJourneyVisit};
use vrcx_0_core::screenshots::{
    ScreenshotLibraryImage, ScreenshotTimeWindow, ScreenshotWindowImages,
};
use vrcx_0_core::OwnerId;
use vrcx_0_native_kit::components::{icon, spinner, Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::dates::{
    format_clock, format_date_label, format_date_time, time_to_text, DateOptions, DatePrefs,
    MonthStyle, Numeric, TimeUnitLabels,
};
use vrcx_0_native_kit::i18n::{t, t_count};
use vrcx_0_native_kit::images::RemoteImage;
use vrcx_0_native_kit::overlay::{hint_tooltip, Align, HoverCard, Side};
use vrcx_0_native_kit::page::empty_state;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::sidebar_list::SidebarList;
use vrcx_0_native_kit::theme::{text, text_features, theme};
use vrcx_0_native_kit::virtual_list::VirtualListState;

use super::journey_model::{
    build_visit_view, day_bounds, days_in_range, group_by_day, merge_visits, page_window,
    summarize_day, visit_key, Density, DensityLimits, Person, VisitView, PAGE_DAYS,
    PHOTO_PREVIEW_LIMIT,
};
use super::model::utc_offset_minutes;
use super::style::{face, thumb, Act};
use super::{loading, naive_ms, no_history, ActivityPage};
use crate::entity::actions::{self, WorldTarget};
use crate::entity::decorations::{profile_avatar_frame, profile_nameplate};
use crate::entity::hover_card::UserHoverCard;
use crate::entity::location::Location;
use crate::entity::text::date_prefs;
use crate::entity::user::affinity_badge;
use crate::roster::Friend;
use vrcx_0_native_kit::layout::EmptyVariant;

/// `MAX_ACTIVE_THUMBNAIL_REQUESTS`.
const MAX_ACTIVE_THUMBNAILS: usize = 2;
/// A row's height before it is measured. The list draws eight of these past
/// the viewport, which is how near the end the next days start to load.
const ESTIMATED_ROW: f32 = 90.;

/// One screenshot thumbnail's request.
#[derive(Clone, Debug)]
enum Thumb {
    Loading,
    Ready(String),
    Failed,
}

/// One row of the list, built once per change of what it shows.
enum JourneyRow {
    Day {
        day_key: String,
        worlds: usize,
        friends: usize,
        photos: i64,
    },
    Visit {
        view: Box<VisitView>,
        day_start: i64,
        /// The day's last visit.
        last: bool,
    },
    /// The spinner after the rows; drawing it asks for the next days.
    More,
}

impl JourneyRow {
    fn key(&self, loaded_days: usize, failed: bool) -> SharedString {
        match self {
            JourneyRow::Day { day_key, .. } => format!("day:{day_key}"),
            JourneyRow::Visit { view, .. } => format!("visit:{}", view.key),
            // Measured again after each page, so it is drawn (and asks for
            // the next page) as soon as it is near the viewport.
            // A failed page draws a retry row of another height.
            JourneyRow::More => format!("more:{loaded_days}:{failed}"),
        }
        .into()
    }
}

/// What the rows were built from.
#[derive(PartialEq)]
struct RowsKey {
    revision: u64,
    density: Density,
    favorites: HashSet<String>,
    home: String,
}

/// The days' headers and visits, then the spinner row.
fn build_rows(
    visits: &[ActivityJourneyVisit],
    photos: &HashMap<String, ScreenshotWindowImages>,
    favorites: &HashSet<String>,
    home: &str,
    limits: DensityLimits,
) -> Vec<JourneyRow> {
    let photo_total =
        |visit: &ActivityJourneyVisit| photos.get(&visit_key(visit)).map_or(0, |p| p.total);
    let mut rows = Vec::with_capacity(visits.len() + 1);
    for (day_key, visits) in group_by_day(visits) {
        let day_start = day_bounds(&day_key).0;
        let (worlds, friends) = summarize_day(&visits, favorites);
        rows.push(JourneyRow::Day {
            day_key,
            worlds,
            friends,
            photos: visits.iter().map(photo_total).sum(),
        });
        let last = visits.len() - 1;
        rows.extend(
            visits
                .iter()
                .enumerate()
                .map(|(index, visit)| JourneyRow::Visit {
                    view: Box::new(build_visit_view(
                        visit,
                        favorites,
                        photo_total(visit),
                        home,
                        limits,
                    )),
                    day_start,
                    last: index == last,
                }),
        );
    }
    rows.push(JourneyRow::More);
    rows
}

/// `useActivityJourneyFeed`'s state.
pub(crate) struct JourneyState {
    days: Vec<String>,
    days_loaded: bool,
    /// What the days were read for (owner, refresh count).
    days_key: Option<(String, u64)>,
    days_request: u64,
    /// The range `day_list` was cut for (from, to ms).
    range_key: Option<(Option<i64>, Option<i64>)>,
    /// `journeyDaysInRange`.
    day_list: Vec<String>,
    visits: Vec<ActivityJourneyVisit>,
    photos: HashMap<String, ScreenshotWindowImages>,
    loaded_days: usize,
    loading: bool,
    error: String,
    /// Bumped by each restart, so a stale answer is dropped.
    generation: u64,
    /// `refresh()`'s counter.
    pub nonce: u64,
    scan_started: bool,
    thumbs: HashMap<String, Thumb>,
    queue: VecDeque<String>,
    active: usize,
    /// Bumped by each change of `visits` or `photos`.
    revision: u64,
    rows: Rc<Vec<JourneyRow>>,
    rows_key: Option<RowsKey>,
    list: VirtualListState,
    /// Whether [`JourneyRow::More`] was drawn since the last page arrived.
    more_drawn: Rc<Cell<bool>>,
}

impl Default for JourneyState {
    fn default() -> Self {
        Self {
            days: Vec::new(),
            days_loaded: false,
            days_key: None,
            days_request: 0,
            range_key: None,
            day_list: Vec::new(),
            visits: Vec::new(),
            photos: HashMap::new(),
            loaded_days: 0,
            loading: false,
            error: String::new(),
            generation: 0,
            nonce: 0,
            scan_started: false,
            thumbs: HashMap::new(),
            queue: VecDeque::new(),
            active: 0,
            revision: 0,
            rows: Rc::default(),
            rows_key: None,
            list: VirtualListState::new(ESTIMATED_ROW),
            more_drawn: Rc::default(),
        }
    }
}

impl JourneyState {
    /// `loading || (ownerUserId && !daysLoaded)`.
    pub fn is_loading(&self, owner: &str) -> bool {
        self.loading || (!owner.is_empty() && !self.days_loaded)
    }

    /// Whether anything was asked for.
    pub fn active(&self) -> bool {
        self.days_key.is_some()
    }

    fn has_more(&self) -> bool {
        self.loaded_days < self.day_list.len()
    }
}

/// `loadPhotos`' windows.
fn photo_windows(visits: &[ActivityJourneyVisit]) -> Vec<ScreenshotTimeWindow> {
    visits
        .iter()
        .map(|v| ScreenshotTimeWindow {
            from_ms: v.start_ms,
            to_ms: v.end_ms,
        })
        .collect()
}

/// How many of the newest days a reload reads: down to the oldest one that
/// was loaded, a first page when none was.
fn reload_len(days: &[String], oldest: Option<&str>) -> usize {
    oldest
        .map_or(PAGE_DAYS, |oldest| {
            days.iter().filter(|day| day.as_str() >= oldest).count()
        })
        .min(days.len())
}

/// A page of visits mapped to their photos by `journeyVisitKey`.
fn photo_map(
    visits: &[ActivityJourneyVisit],
    windows: Vec<ScreenshotWindowImages>,
) -> HashMap<String, ScreenshotWindowImages> {
    visits
        .iter()
        .zip(windows)
        .map(|(visit, images)| (visit_key(visit), images))
        .collect()
}

impl ActivityPage {
    // -------------------------------------------------------- Loads

    fn journey_range_ms(&self) -> (Option<i64>, Option<i64>) {
        (
            self.journey_range.from.map(naive_ms),
            self.journey_range.to.map(naive_ms),
        )
    }

    /// Reads the days when the owner or the refresh count changed, cuts
    /// them to the range, and starts the first page.
    pub(super) fn ensure_journey(&mut self, cx: &mut Context<Self>) {
        if self.owner.is_empty() {
            return;
        }
        let key = (self.owner.clone(), self.journey.nonce);
        if self.journey.days_key.as_ref() != Some(&key) {
            self.journey.days_key = Some(key);
            self.journey.days_loaded = false;
            self.load_journey_days(cx);
        } else if self.journey.days_loaded
            && self.journey.range_key != Some(self.journey_range_ms())
        {
            self.apply_journey_range(cx);
        }
        self.start_scan(cx);
    }

    /// The refresh button.
    pub(super) fn refresh_journey(&mut self, cx: &mut Context<Self>) {
        self.journey.nonce += 1;
        self.ensure_journey(cx);
    }

    /// Reads the days and the loaded stretch of visits again, keeping the
    /// shown rows and the scroll until the answer is there.
    pub(super) fn reload_journey_quietly(&mut self, cx: &mut Context<Self>) {
        if !self.journey.days_loaded || self.owner.is_empty() {
            return;
        }
        if self.journey.loading {
            // A page is being read from what may be gone: start over.
            self.refresh_journey(cx);
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        let oldest = self
            .journey
            .loaded_days
            .min(self.journey.day_list.len())
            .checked_sub(1)
            .map(|index| self.journey.day_list[index].clone());
        let (from, to) = self.journey_range_ms();
        let days_input = ActivityJourneyDaysInput {
            owner_user_id: OwnerId::new(self.owner.clone()),
            utc_offset_minutes: utc_offset_minutes(),
        };
        let owner = OwnerId::new(self.owner.clone());
        let generation = self.journey.generation;
        // Holds back the next page until the rows are replaced.
        self.journey.loading = true;
        self.journey.scan_started = false;
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    let data = h.local_data();
                    let days = data
                        .activity_journey_days(days_input)
                        .map_err(|e| e.to_string())?;
                    let list = days_in_range(&days, from, to);
                    let count = reload_len(&list, oldest.as_deref());
                    let visits = match (list.first(), list[..count].last()) {
                        (Some(first), Some(last)) => {
                            let (window_from, window_to) =
                                (day_bounds(last).0, day_bounds(first).1);
                            data.activity_journey_visits(ActivityJourneyDayInput {
                                owner_user_id: owner,
                                from_ms: from.map_or(window_from, |f| window_from.max(f)),
                                to_ms: to.map_or(window_to, |t| window_to.min(t + 1)),
                            })
                            .map_err(|e| e.to_string())?
                        }
                        _ => Vec::new(),
                    };
                    let windows = photo_windows(&visits);
                    let photos = if windows.is_empty() {
                        Vec::new()
                    } else {
                        h.screenshots()
                            .screenshots_in_windows(&windows, PHOTO_PREVIEW_LIMIT, false, "")
                            .unwrap_or_default()
                    };
                    Ok::<_, String>((days, list, count, visits, photos))
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |p, cx| {
                if p.journey.generation != generation {
                    return;
                }
                p.journey.loading = false;
                match result {
                    Ok((days, list, count, visits, photos)) => {
                        p.journey.photos = photo_map(&visits, photos);
                        p.journey.days = days;
                        p.journey.day_list = list;
                        p.journey.loaded_days = count;
                        // Merging with nothing keeps the usual order.
                        p.journey.visits = merge_visits(&[], &visits);
                        p.journey.revision += 1;
                        p.journey.more_drawn.set(false);
                        p.journey.error.clear();
                        p.after_journey_visits(cx);
                        p.start_scan(cx);
                    }
                    Err(error) => tracing::warn!("activity journey reload failed: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// `appActivityJourneyDays`.
    fn load_journey_days(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.journey.days_request += 1;
        let request = self.journey.days_request;
        let input = ActivityJourneyDaysInput {
            owner_user_id: OwnerId::new(self.owner.clone()),
            utc_offset_minutes: utc_offset_minutes(),
        };
        cx.spawn(async move |this, cx| {
            let result = backend
                .call(move |h| {
                    h.local_data()
                        .activity_journey_days(input)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let _ = this.update(cx, |page, cx| {
                if page.journey.days_request != request {
                    return;
                }
                page.journey.days_loaded = true;
                match result {
                    Ok(days) => {
                        page.journey.days = days;
                        page.apply_journey_range(cx);
                    }
                    Err(error) => {
                        page.journey.days.clear();
                        page.apply_journey_range(cx);
                        page.journey.error = error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// `dayList`: the days of the range, then the pages start over.
    fn apply_journey_range(&mut self, cx: &mut Context<Self>) {
        let (from, to) = self.journey_range_ms();
        self.journey.range_key = Some((from, to));
        self.journey.day_list = days_in_range(&self.journey.days, from, to);
        self.restart_pages(cx);
    }

    /// The effect on `loadPage`: empties the feed and loads the first page.
    fn restart_pages(&mut self, cx: &mut Context<Self>) {
        self.journey.generation += 1;
        self.journey.visits.clear();
        self.journey.photos.clear();
        self.journey.revision += 1;
        self.journey.more_drawn.set(false);
        self.journey.loaded_days = 0;
        self.journey.error.clear();
        self.journey.loading = false;
        let generation = self.journey.generation;
        self.load_page(generation, 0, cx);
        cx.notify();
    }

    /// `loadMore`.
    fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.journey.loading || !self.journey.has_more() {
            return;
        }
        let (generation, start) = (self.journey.generation, self.journey.loaded_days);
        self.load_page(generation, start, cx);
    }

    /// Asks again for the page that failed.
    fn retry_page(&mut self, cx: &mut Context<Self>) {
        self.journey.error.clear();
        self.journey.revision += 1;
        self.load_more(cx);
        cx.notify();
    }

    /// `loadPage`: a window of days' visits, then their screenshots.
    fn load_page(&mut self, generation: u64, start: usize, cx: &mut Context<Self>) {
        let (from, to) = self.journey_range_ms();
        let Some((window_from, window_to)) = page_window(&self.journey.day_list, start, from, to)
        else {
            return;
        };
        if self.owner.is_empty() {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.journey.loading = true;
        let input = ActivityJourneyDayInput {
            owner_user_id: OwnerId::new(self.owner.clone()),
            from_ms: window_from,
            to_ms: window_to,
        };
        cx.spawn(async move |this, cx| {
            let page = backend
                .call(move |h| {
                    h.local_data()
                        .activity_journey_visits(input)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into()));
            let page = match page {
                Ok(page) => page,
                Err(error) => {
                    let _ = this.update(cx, |p, cx| {
                        if p.journey.generation == generation {
                            p.journey.error = error;
                            p.journey.loading = false;
                            p.journey.revision += 1;
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let kept = page.clone();
            let live = this
                .update(cx, |p, cx| {
                    if p.journey.generation != generation {
                        return false;
                    }
                    p.journey.visits = merge_visits(&p.journey.visits, &page);
                    p.journey.loaded_days = start + PAGE_DAYS;
                    p.journey.revision += 1;
                    p.journey.more_drawn.set(false);
                    p.after_journey_visits(cx);
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !live {
                return;
            }
            let windows = photo_windows(&kept);
            let photos = if windows.is_empty() {
                Vec::new()
            } else {
                backend
                    .call(move |h| {
                        h.screenshots()
                            .screenshots_in_windows(&windows, PHOTO_PREVIEW_LIMIT, false, "")
                            .ok()
                    })
                    .await
                    .flatten()
                    .unwrap_or_default()
            };
            let _ = this.update(cx, |p, cx| {
                if p.journey.generation != generation {
                    return;
                }
                p.journey.photos.extend(photo_map(&kept, photos));
                p.journey.revision += 1;
                p.journey.loading = false;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The worlds' pictures and the friends' faces the visits show.
    fn after_journey_visits(&mut self, cx: &mut Context<Self>) {
        let favorites = self.session.read(cx).roster.favorites.clone();
        let worlds: Vec<String> = self
            .journey
            .visits
            .iter()
            .filter(|v| v.world_image_url.is_empty() && !v.world_id.is_empty())
            .map(|v| v.world_id.clone())
            .collect();
        let people: Vec<String> = self
            .journey
            .visits
            .iter()
            .flat_map(|v| &v.companions)
            .filter(|c| !c.user_id.is_empty() && (c.is_friend || favorites.contains(&c.user_id)))
            .map(|c| c.user_id.clone())
            .collect();
        self.request_worlds(worlds, cx);
        self.request_faces(people, cx);
    }

    /// `startScreenshotLibraryScan(false)`, then the photos again once a
    /// scan has finished.
    fn start_scan(&mut self, cx: &mut Context<Self>) {
        if self.journey.scan_started {
            return;
        }
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        self.journey.scan_started = true;
        cx.spawn(async move |this, cx| {
            let ran = backend
                .call_async(move |h| async move {
                    let mut scan = h.screenshots().scan_status();
                    let mut ran = scan.running;
                    if !scan.running {
                        scan = h.start_screenshot_library_scan(false);
                        ran = scan.running;
                    }
                    while scan.running {
                        tokio::time::sleep(Duration::from_millis(300)).await;
                        scan = h.screenshots().scan_status();
                    }
                    ran
                })
                .await
                .unwrap_or(false);
            if !ran {
                return;
            }
            let Ok((visits, generation)) =
                this.update(cx, |p, _| (p.journey.visits.clone(), p.journey.generation))
            else {
                return;
            };
            let windows = photo_windows(&visits);
            if windows.is_empty() {
                return;
            }
            let photos = backend
                .call(move |h| {
                    h.screenshots()
                        .screenshots_in_windows(&windows, PHOTO_PREVIEW_LIMIT, false, "")
                        .ok()
                })
                .await
                .flatten();
            let Some(photos) = photos else {
                return;
            };
            let _ = this.update(cx, |p, cx| {
                if p.journey.generation == generation {
                    p.journey.photos = photo_map(&visits, photos);
                    p.journey.revision += 1;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The infinite scroll: `IntersectionObserver` on a sentinel 600px
    /// below the list becomes a check of whether the last row was drawn.
    pub(super) fn watch_journey_scroll(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            if this
                .update(cx, |page, cx| page.check_journey_scroll(cx))
                .is_err()
            {
                break;
            }
        })
        .detach();
    }

    fn check_journey_scroll(&mut self, cx: &mut Context<Self>) {
        if self.mode != Some(super::journey_model::PageMode::Journey)
            || !self.journey.days_loaded
            || self.journey.loading
            // A failed page waits for the retry button.
            || !self.journey.error.is_empty()
            || !self.journey.has_more()
            || !self.journey.more_drawn.get()
        {
            return;
        }
        self.load_more(cx);
    }

    // -------------------------------------------------------- Thumbnails

    /// `requestScreenshotThumbnail`: queued, two at a time.
    fn request_thumb(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.journey.thumbs.contains_key(path) {
            return;
        }
        self.journey.thumbs.insert(path.to_string(), Thumb::Loading);
        self.journey.queue.push_back(path.to_string());
        self.pump_thumbs(cx);
    }

    fn pump_thumbs(&mut self, cx: &mut Context<Self>) {
        while self.journey.active < MAX_ACTIVE_THUMBNAILS {
            let Some(path) = self.journey.queue.pop_front() else {
                return;
            };
            let Some(backend) = self.session.read(cx).backend.clone() else {
                return;
            };
            self.journey.active += 1;
            let key = path.clone();
            cx.spawn(async move |this, cx| {
                let result = backend
                    .call(move |h| h.screenshots().ensure_thumbnail(&path).ok())
                    .await
                    .flatten();
                let _ = this.update(cx, |page, cx| {
                    page.journey.active = page.journey.active.saturating_sub(1);
                    let thumb = result.map_or(Thumb::Failed, Thumb::Ready);
                    page.journey.thumbs.insert(key, thumb);
                    page.pump_thumbs(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    // -------------------------------------------------------- Body

    /// `ActivityJourneyView`.
    pub(super) fn journey_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let loading_now = self.journey.is_loading(&self.owner);
        let has_visits = !self.journey.visits.is_empty();
        if !self.journey.error.is_empty() && !has_visits {
            let error = self.journey.error.clone();
            return empty_state(
                t("view.activity.error.failed_to_load", cx),
                Some(&error),
                EmptyVariant::Page,
                cx,
            )
            .icon("calendar-days")
            .into_any_element();
        }
        if loading_now && !has_visits {
            return loading("act-journey-loading", cx);
        }
        if !has_visits && !self.journey.has_more() {
            let description = t("view.activity.journey.empty.description", cx);
            let filtered = self.journey_range.from.is_some() || self.journey_range.to.is_some();
            return if filtered {
                empty_state(
                    t("view.activity.journey.empty.filtered_title", cx),
                    Some(&description),
                    EmptyVariant::Page,
                    cx,
                )
                .icon("calendar-days")
                .into_any_element()
            } else {
                no_history(
                    "calendar-days",
                    t("view.activity.journey.empty.title", cx),
                    description,
                    &self.session,
                    cx,
                )
            };
        }

        self.sync_rows(cx);
        let act = Act::new(cx);
        let (prefs, decorations) = {
            let s = self.session.read(cx);
            (
                date_prefs(s),
                (
                    s.pref_bool("showActivityJourneyAvatarFrame", true),
                    s.pref_bool("showActivityJourneyNameplate", true),
                ),
            )
        };
        let (rows, page) = (self.journey.rows.clone(), cx.entity());
        let list = SidebarList::new("act-journey", &self.journey.list, move |ix, window, cx| {
            let Some(row) = rows.get(ix) else {
                return div().into_any_element();
            };
            // The list draws its rows after the page's own render.
            page.update(cx, |page, cx| {
                page.journey_row(row, &prefs, decorations, &act, window, cx)
            })
        })
        .padding(0., 4., 0.);
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(list)
            .into_any_element()
    }

    /// Builds the rows again when what they show has changed. Drawing a
    /// frame must not: a busy instance holds over a hundred people.
    fn sync_rows(&mut self, cx: &App) {
        let home = self.home_world_id(cx);
        let favorites = &self.session.read(cx).roster.favorites;
        let journey = &mut self.journey;
        if journey.rows_key.as_ref().is_some_and(|key| {
            key.revision == journey.revision
                && key.density == self.density
                && key.home == home
                && key.favorites == *favorites
        }) {
            return;
        }
        let rows = build_rows(
            &journey.visits,
            &journey.photos,
            favorites,
            &home,
            self.density.limits(),
        );
        let failed = !journey.error.is_empty();
        journey.list.set_rows(
            rows.iter()
                .map(|r| r.key(journey.loaded_days, failed))
                .collect(),
            format!("{}:{}", journey.generation, self.density.name()),
        );
        journey.rows = Rc::new(rows);
        journey.rows_key = Some(RowsKey {
            revision: journey.revision,
            density: self.density,
            favorites: favorites.clone(),
            home,
        });
    }

    fn journey_row(
        &mut self,
        row: &JourneyRow,
        prefs: &DatePrefs,
        decorations: (bool, bool),
        act: &Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = match row {
            JourneyRow::Day {
                day_key,
                worlds,
                friends,
                photos,
            } => Self::day_header(day_key, *worlds, *friends, *photos, prefs, act, cx),
            JourneyRow::Visit {
                view,
                day_start,
                last,
            } => {
                self.request_visit_thumbs(&view.key, cx);
                let item = if view.brief {
                    self.brief_item(view, *last, *day_start, prefs, act, cx)
                } else {
                    self.visit_item(view, *last, *day_start, prefs, decorations, act, window, cx)
                };
                div()
                    .w_full()
                    .when(*last, |el| el.pb(px(24.)))
                    .child(item)
                    .into_any_element()
            }
            JourneyRow::More => {
                self.journey.more_drawn.set(true);
                let loading = self.journey.is_loading(&self.owner);
                let failed = !loading && !self.journey.error.is_empty();
                let retry = failed.then(|| {
                    let page = cx.weak_entity();
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(text::SM))
                        .child(t("view.activity.error.failed_to_load", cx))
                        .child(
                            Button::new("act-journey-retry", t("common.action.retry", cx))
                                .variant(ButtonVariant::Outline)
                                .size(ButtonSize::Sm)
                                .on_click(move |_, _, cx| {
                                    let _ = page.update(cx, |page, cx| page.retry_page(cx));
                                }),
                        )
                });
                div()
                    .flex()
                    .justify_center()
                    .py(px(16.))
                    .children(loading.then(|| spinner("act-journey-spin", cx)))
                    .children(retry)
                    .into_any_element()
            }
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(1920.))
            .child(content)
            .into_any_element()
    }

    /// Asks for the thumbnails of the photos a drawn visit shows.
    fn request_visit_thumbs(&mut self, key: &str, cx: &mut Context<Self>) {
        let limit = self.density.limits().photos;
        let missing: Vec<String> = self
            .journey
            .photos
            .get(key)
            .into_iter()
            .flat_map(|p| p.images.iter().take(limit))
            .filter(|image| !self.journey.thumbs.contains_key(&image.path))
            .map(|image| image.path.clone())
            .collect();
        for path in missing {
            self.request_thumb(&path, cx);
        }
    }

    /// `JourneyDay`'s sticky header (a plain one here).
    fn day_header(
        day_key: &str,
        worlds: usize,
        friends: usize,
        photo_count: i64,
        prefs: &DatePrefs,
        act: &Act,
        cx: &App,
    ) -> AnyElement {
        let mut parts = vec![t_count(
            "view.activity.journey.world_count",
            worlds as i64,
            &[("count", worlds.to_string())],
            cx,
        )
        .to_string()];
        if friends > 0 {
            parts.push(
                t_count(
                    "view.activity.journey.friend_count",
                    friends as i64,
                    &[("count", friends.to_string())],
                    cx,
                )
                .to_string(),
            );
        }
        if photo_count > 0 {
            parts.push(
                t_count(
                    "view.activity.journey.photo_count",
                    photo_count,
                    &[("count", photo_count.to_string())],
                    cx,
                )
                .to_string(),
            );
        }
        let p = theme(cx).palette().clone();
        let (foreground, muted) = (p.get("foreground"), p.get("muted-foreground"));
        div()
            .flex()
            .items_start()
            .gap(px(12.))
            .mb(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(act.edge)
            .child(
                div()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(foreground)
                    .child(format_date_label(day_key, prefs)),
            )
            .child(
                div()
                    .mt(px(vrcx_0_native_kit::theme::baseline_margins(
                        &[(text::SM, text::SM_LINE), (text::XS, text::XS_LINE)],
                        cx,
                    )[1]))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(muted)
                    .child(parts.join(" · ")),
            )
            .into_any_element()
    }

    /// The timeline's left side: the time column and the axis.
    fn axis(
        time: AnyElement,
        dot: AnyElement,
        line_top: f32,
        last: bool,
        act: &Act,
    ) -> (AnyElement, AnyElement) {
        let time_col = div()
            .flex_none()
            .w(px(64.))
            .flex()
            .flex_col()
            .items_end()
            .child(time)
            .into_any_element();
        let axis = div()
            .relative()
            .flex_none()
            .w(px(16.))
            .when(!last, |el| {
                el.child(
                    div()
                        .absolute()
                        .left(px(7.5))
                        .top(px(line_top))
                        .bottom_0()
                        .w(px(1.))
                        .bg(act.edge),
                )
            })
            .child(dot)
            .into_any_element();
        (time_col, axis)
    }

    /// `BriefVisitItem`.
    fn brief_item(
        &self,
        view: &VisitView,
        last: bool,
        day_start: i64,
        prefs: &DatePrefs,
        act: &Act,
        cx: &mut App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let muted = p.get("muted-foreground");
        let visit = &view.visit;
        let time = div()
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .font_features(text_features(&["tnum"]))
            .text_color(muted)
            .child(visit_clock(visit, day_start, prefs))
            .into_any_element();
        let dot = div()
            .absolute()
            .top(px(6.))
            .left(px(5.))
            .size(px(6.))
            .rounded_full()
            .bg(muted.opacity(0.4))
            .into_any_element();
        let (time_col, axis) = Self::axis(time, dot, 12., last, act);
        let location = Location::new(
            SharedString::from(format!("act-jbrief-{}", view.key)),
            visit.location.clone(),
            &self.session,
        )
        .hint(visit.world_name.clone())
        .disable_tooltip()
        .show_instance_id(false);
        div()
            .flex()
            .w_full()
            .gap(px(8.))
            .pb(px(if last { 0. } else { 12. }))
            .child(time_col)
            .child(axis)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(muted)
                    .child(div().min_w_0().child(location))
                    .child(
                        div()
                            .flex_none()
                            .font_features(text_features(&["tnum"]))
                            .child(duration_text(view.duration_ms)),
                    ),
            )
            .into_any_element()
    }

    /// `VisitItem`.
    #[allow(clippy::too_many_arguments)]
    fn visit_item(
        &self,
        view: &VisitView,
        last: bool,
        day_start: i64,
        prefs: &DatePrefs,
        decorations: (bool, bool),
        act: &Act,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let style = DensityStyle::of(self.density);
        let limits = self.density.limits();
        let p = theme(cx).palette().clone();
        let (foreground, muted) = (p.get("foreground"), p.get("muted-foreground"));
        let visit = &view.visit;

        let time = div()
            .flex()
            .flex_col()
            .items_end()
            .child(
                div()
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .font_features(text_features(&["tnum"]))
                    .text_color(foreground)
                    .child(visit_clock(visit, day_start, prefs)),
            )
            .child(
                div()
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .font_features(text_features(&["tnum"]))
                    .text_color(muted)
                    .child(duration_text(view.duration_ms)),
            )
            .into_any_element();
        let dot = div()
            .absolute()
            .top(px(4.))
            .left(px(2.))
            .size(px(12.))
            .rounded_full()
            .border_1()
            .border_color(muted.opacity(0.5))
            .bg(p.get("background"))
            .into_any_element();
        let (time_col, axis) = Self::axis(time, dot, 20., last, act);

        // The world's picture.
        let image = if visit.world_image_url.is_empty() {
            self.world_picture(&visit.world_id, false, cx)
        } else {
            visit.world_image_url.clone()
        };
        let image_height = style.world_image * 3. / 4.;
        let (world_id, world_name) = (visit.world_id.clone(), visit.world_name.clone());
        let world_image = div()
            .id(SharedString::from(format!("act-jworld-{}", view.key)))
            .flex_none()
            .self_start()
            .when(!world_id.is_empty(), |el| {
                el.cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .on_click(move |_, window, cx| {
                        actions::open_world(
                            WorldTarget {
                                target: world_id.clone(),
                                title: world_name.clone(),
                                ..WorldTarget::default()
                            },
                            window,
                            cx,
                        )
                    })
            })
            .child(thumb(
                &image,
                "globe",
                style.world_image,
                image_height,
                act,
                cx,
            ));

        // The location links to the instance history.
        let history_day = super::journey_model::local_day_key_of(visit.end_ms);
        let history_location = visit.location.clone();
        let history_at = visit.end_ms.to_string();
        let location = Location::new(
            SharedString::from(format!("act-jloc-{}", view.key)),
            visit.location.clone(),
            &self.session,
        )
        .hint(visit.world_name.clone())
        .link(false)
        .disable_tooltip()
        .show_instance_id(false)
        .world_name_style(foreground, FontWeight::SEMIBOLD);
        let location = div()
            .id(SharedString::from(format!("act-jloc-btn-{}", view.key)))
            .self_start()
            .min_w_0()
            .max_w_full()
            .overflow_hidden()
            .text_size(px(text::XS))
            .cursor_pointer()
            .hover(|s| s.opacity(0.85))
            .on_click(move |_, window, cx| {
                // `openInInstanceHistory`: `mode=day&day&location&at`.
                crate::route_params::navigate_with(
                    "instance-history",
                    &[
                        ("date", history_day.as_str()),
                        ("location", history_location.as_str()),
                        ("at", history_at.as_str()),
                    ],
                    window,
                    cx,
                )
            })
            .child(location);

        let friends: Vec<&Person> = view
            .shown_people
            .iter()
            .filter(|p| !p.companion.user_id.is_empty() && (p.companion.is_friend || p.is_favorite))
            .collect();
        let strangers: Vec<&Person> = view
            .shown_people
            .iter()
            .filter(|p| !friends.iter().any(|f| std::ptr::eq(*f, *p)))
            .collect();

        let mut content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(style.content_gap))
            .child(location);
        if !friends.is_empty() {
            let mut row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(6.))
                .gap_y(px(4.));
            for person in &friends {
                row = row.child(self.person_chip(
                    &view.key,
                    person,
                    &style,
                    decorations,
                    act,
                    window,
                    cx,
                ));
            }
            content = content.child(row);
        }
        if view.people_count == 0 {
            content = content.child(
                div()
                    .text_size(px(text::XS))
                    .line_height(px(text::XS_LINE))
                    .text_color(muted)
                    .child(t("view.activity.journey.alone", cx)),
            );
        } else if !strangers.is_empty() || !view.other_people.is_empty() {
            let mut row = div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap_x(px(12.))
                .gap_y(px(2.))
                .text_size(px(text::SM))
                .line_height(px(text::SM_LINE))
                .text_color(muted);
            for person in &strangers {
                row = row.child(stranger_name(&view.key, person, foreground));
            }
            if !view.other_people.is_empty() {
                row = row.child(other_people(&view.key, &view.other_people, act, cx));
            }
            content = content.child(row);
        }

        let strip = self
            .journey
            .photos
            .get(&view.key)
            .filter(|photos| photos.total > 0)
            .map(|photos| self.photo_strip(&view.key, photos, limits, &style, act, cx));
        let mut strip_below = None;
        let mut strip_beside = None;
        if let Some(strip) = strip {
            if style.photos_below {
                strip_below = Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .pt(px(4.))
                        .child(
                            div()
                                .text_size(px(text::XS))
                                .line_height(px(text::XS_LINE))
                                .text_color(muted)
                                .child(t("view.activity.journey.screenshots", cx)),
                        )
                        .child(strip),
                );
            } else {
                strip_beside = Some(div().flex_none().child(strip));
            }
        }
        let content = content.children(strip_below);

        div()
            .flex()
            .w_full()
            .gap(px(8.))
            .pb(px(if last { 0. } else { style.item_gap }))
            .child(time_col)
            .child(axis)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(20.))
                    .child(world_image)
                    .child(content)
                    .children(strip_beside),
            )
            .into_any_element()
    }

    /// `PersonChip`.
    #[allow(clippy::too_many_arguments)]
    fn person_chip(
        &self,
        visit_key: &str,
        person: &Person,
        style: &DensityStyle,
        decorations: (bool, bool),
        act: &Act,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let (foreground, muted) = (p.get("foreground"), p.get("muted-foreground"));
        let user_id = person.companion.user_id.clone();
        let name = person.companion.display_name.clone();
        let friend: Option<Friend> = self.session.read(cx).roster.friends.get(&user_id).cloned();
        let id = SharedString::from(format!("act-jchip-{visit_key}-{user_id}"));
        let size = if style.two_line { 32. } else { 24. };
        let frame_id = friend
            .as_ref()
            .filter(|_| decorations.0)
            .map(|f| f.icon_frame.trim().to_string())
            .unwrap_or_default();
        let plate_id = friend
            .as_ref()
            .filter(|_| decorations.1)
            .map(|f| f.nameplate.trim().to_string())
            .unwrap_or_default();
        let frame = (!frame_id.is_empty())
            .then(|| {
                profile_avatar_frame(
                    SharedString::from(format!("{id}-frame")),
                    &frame_id,
                    false,
                    size,
                    &self.session,
                    window,
                    cx,
                )
            })
            .flatten();
        let plate = (!plate_id.is_empty())
            .then(|| {
                profile_nameplate(
                    SharedString::from(format!("{id}-plate")),
                    &plate_id,
                    false,
                    p.get("background"),
                    6.,
                    &self.session,
                    window,
                    cx,
                )
            })
            .flatten();
        let avatar = div()
            .relative()
            .flex_none()
            .size(px(size))
            .child(face(&self.face_url(&user_id, cx), size, act, cx))
            .children(frame);
        let badge = affinity_badge(false, person.is_favorite, true, None, cx)
            .filter(|_| person.is_favorite);
        let shared = (style.two_line && person.companion.shared_ms > 0)
            .then(|| duration_text(person.companion.shared_ms));
        let (open_id, open_name) = (user_id.clone(), name.clone());
        let chip = div()
            .id(id.clone())
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .w(px(200.))
            .h(px(if style.two_line { 40. } else { 32. }))
            .pl(px(4.))
            .pr(px(12.))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(move |s| s.bg(act.track))
            .on_click(move |_, window, cx| {
                actions::open_user((open_id.clone(), open_name.clone()), window, cx)
            })
            .children(plate)
            .child(avatar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .max_w_full()
                            .min_w_0()
                            .text_size(px(text::SM))
                            .line_height(px(16.))
                            .text_color(foreground)
                            .child(div().min_w_0().truncate().child(name))
                            .children(badge),
                    )
                    .children(shared.map(|shared| {
                        div()
                            .text_size(px(text::XS))
                            .line_height(px(16.))
                            .font_features(text_features(&["tnum"]))
                            .text_color(muted)
                            .child(shared)
                    })),
            );
        UserHoverCard::new(SharedString::from(format!("{id}-hc")), user_id, chip)
            .side(Side::Bottom)
            .into_any_element()
    }

    /// `JourneyPhotos`.
    fn photo_strip(
        &self,
        visit_key: &str,
        photos: &ScreenshotWindowImages,
        limits: DensityLimits,
        style: &DensityStyle,
        act: &Act,
        cx: &mut App,
    ) -> AnyElement {
        let shown: Vec<&ScreenshotLibraryImage> =
            photos.images.iter().take(limits.photos).collect();
        let hidden = photos.total - shown.len() as i64;
        let muted = theme(cx).palette().get("muted-foreground");
        let height = style.photo * 9. / 16.;
        let mut row = div().flex().flex_wrap().min_w_0().gap(px(6.));
        for image in shown {
            let content = crate::dialogs::image_viewer::Content {
                url: image.path.clone(),
                source_path: image.path.clone(),
                file_name: image.file_name.clone(),
                ..Default::default()
            };
            let failed = icon("image", 16., muted);
            let body: AnyElement = match self.journey.thumbs.get(&image.path) {
                Some(Thumb::Ready(url)) => RemoteImage::new(url.clone())
                    .size_hint(style.photo)
                    .fallback(failed)
                    .into_any_element(),
                Some(Thumb::Failed) => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(failed)
                    .into_any_element(),
                _ => div().size_full().into_any_element(),
            };
            let track = act.track;
            row = row.child(
                div()
                    .id(SharedString::from(format!(
                        "act-jphoto-{visit_key}-{}",
                        image.path
                    )))
                    .flex_none()
                    .w(px(style.photo))
                    .h(px(height))
                    .overflow_hidden()
                    .rounded(px(6.))
                    .bg(track)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_click(move |_, window, cx| {
                        crate::dialogs::image_viewer::open_with(content.clone(), None, window, cx);
                    })
                    .child(body),
            );
        }
        if hidden > 0 {
            let label = t("view.activity.journey.open_in_screenshots", cx);
            let track = act.track;
            // `openInManager`: the first photo's `path`.
            let first_path = photos
                .images
                .first()
                .map(|image| image.path.clone())
                .unwrap_or_default();
            row = row.child(hint_tooltip(
                SharedString::from(format!("act-jmore-tip-{visit_key}")),
                div()
                    .id(SharedString::from(format!("act-jmore-{visit_key}")))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(48.))
                    .h(px(height))
                    .rounded(px(6.))
                    .bg(track)
                    .text_size(px(text::SM))
                    .font_features(text_features(&["tnum"]))
                    .text_color(muted)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .on_click(move |_, window, cx| {
                        if first_path.is_empty() {
                            return;
                        }
                        crate::route_params::navigate_with(
                            "tool-screenshot-metadata",
                            &[("path", first_path.as_str())],
                            window,
                            cx,
                        )
                    })
                    .child(format!("+{hidden}")),
                label,
            ));
        }
        row.into_any_element()
    }
}

/// `DENSITY_STYLES`.
struct DensityStyle {
    /// The gap below an item (`not-last:pb-*`).
    item_gap: f32,
    content_gap: f32,
    world_image: f32,
    two_line: bool,
    photo: f32,
    photos_below: bool,
}

impl DensityStyle {
    fn of(density: Density) -> Self {
        match density {
            Density::Standard => Self {
                item_gap: 40.,
                content_gap: 12.,
                world_image: 176.,
                two_line: true,
                photo: 144.,
                photos_below: true,
            },
            Density::Compact => Self {
                item_gap: 24.,
                content_gap: 10.,
                world_image: 160.,
                two_line: false,
                photo: 112.,
                photos_below: true,
            },
            Density::Dense => Self {
                item_gap: 16.,
                content_gap: 8.,
                world_image: 128.,
                two_line: false,
                photo: 96.,
                photos_below: false,
            },
        }
    }
}

/// `VisitClock`: the time, with the date when the visit began on an
/// earlier day.
fn visit_clock(visit: &ActivityJourneyVisit, day_start_ms: i64, prefs: &DatePrefs) -> String {
    if visit.start_ms < day_start_ms {
        let options = DateOptions::new()
            .month(MonthStyle::Numeric)
            .day(Numeric::Numeric)
            .hour(Numeric::TwoDigit)
            .minute(Numeric::TwoDigit);
        format_date_time(visit.start_ms, &options, prefs, None, "")
    } else {
        format_clock(visit.start_ms, prefs, false)
    }
}

/// `timeToText(ms)`.
fn duration_text(ms: i64) -> String {
    time_to_text(ms as f64, false, &TimeUnitLabels::default(), " ")
}

/// `StrangerName`: a name with the shared time in a tooltip.
fn stranger_name(visit_key: &str, person: &Person, hover: Hsla) -> AnyElement {
    let user_id = person.companion.user_id.clone();
    let name = person.companion.display_name.clone();
    let id = SharedString::from(format!("act-jstranger-{visit_key}-{}", person.key));
    let enabled = !user_id.is_empty();
    let open_name = name.clone();
    hint_tooltip(
        SharedString::from(format!("{id}-tip")),
        div()
            .id(id)
            .max_w(px(160.))
            .truncate()
            .when(enabled, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.text_color(hover))
                    .on_click(move |_, window, cx| {
                        actions::open_user((user_id.clone(), open_name.clone()), window, cx)
                    })
            })
            .child(name),
        duration_text(person.companion.shared_ms),
    )
    .into_any_element()
}

/// `OtherPeople`: "N others" with their names in a hover card.
fn other_people(visit_key: &str, people: &[Person], act: &Act, cx: &App) -> AnyElement {
    let label = t_count(
        "view.activity.journey.others_count",
        people.len() as i64,
        &[("count", people.len().to_string())],
        cx,
    );
    let rows: Vec<(String, String, i64)> = people
        .iter()
        .map(|p| {
            (
                p.companion.user_id.clone(),
                p.companion.display_name.clone(),
                p.companion.shared_ms,
            )
        })
        .collect();
    let id = SharedString::from(format!("act-jothers-{visit_key}"));
    let track = act.track;
    HoverCard::new(
        id.clone(),
        div().id(id.clone()).cursor_pointer().child(label),
    )
    .side(Side::Bottom)
    .align(Align::Start)
    .side_offset(6.)
    .delays(Duration::from_millis(250), Duration::from_millis(120))
    .width(256.)
    .padding(6.)
    .content(move |window, cx| {
        let p = theme(cx).palette().clone();
        let (foreground, muted) = (p.get("foreground"), p.get("muted-foreground"));
        let mut list = div()
            .id(SharedString::from(format!("{id}-list")))
            .flex()
            .flex_col()
            .max_h(px(288.))
            .smooth_scroll_y(window, cx);
        for (index, (user_id, name, shared)) in rows.iter().enumerate() {
            let enabled = !user_id.is_empty();
            let (open_id, open_name) = (user_id.clone(), name.clone());
            list = list.child(
                div()
                    .id(SharedString::from(format!("{id}-row-{index}")))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .w_full()
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .text_size(px(text::SM))
                    .line_height(px(text::SM_LINE))
                    .text_color(foreground)
                    .when(enabled, |el| {
                        el.cursor_pointer().hover(move |s| s.bg(track)).on_click(
                            move |_, window, cx| {
                                actions::open_user((open_id.clone(), open_name.clone()), window, cx)
                            },
                        )
                    })
                    .child(div().min_w_0().truncate().child(name.clone()))
                    .children((*shared > 0).then(|| {
                        div()
                            .flex_none()
                            .text_size(px(text::XS))
                            .font_features(text_features(&["tnum"]))
                            .text_color(muted)
                            .child(duration_text(*shared))
                    })),
            );
        }
        list
    })
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400_000;

    fn visit(location: &str, start_ms: i64) -> ActivityJourneyVisit {
        ActivityJourneyVisit {
            location: location.into(),
            world_id: location.into(),
            start_ms,
            end_ms: start_ms + 3_600_000,
            ..ActivityJourneyVisit::default()
        }
    }

    #[test]
    fn a_reload_reads_down_to_the_oldest_loaded_day() {
        let days: Vec<String> = (1..=10).rev().map(|d| format!("2024-03-{d:02}")).collect();
        assert_eq!(reload_len(&days, None), PAGE_DAYS);
        assert_eq!(reload_len(&days, Some("2024-03-04")), 7);
        // A new day on top is read with them; a deleted oldest one is not.
        assert_eq!(reload_len(&days, Some("2024-03-02")), 9);
        assert_eq!(reload_len(&days[..2], None), 2);
        assert_eq!(reload_len(&[], Some("2024-03-02")), 0);
    }

    #[test]
    fn rows_are_day_headers_visits_and_the_spinner() {
        let noon = day_bounds("2024-03-05").0 + DAY / 2;
        let visits = [
            visit("wrld_c", noon),
            visit("wrld_b", noon - 7_200_000),
            visit("wrld_a", noon - DAY),
        ];
        let photos = HashMap::from([(
            visit_key(&visits[0]),
            ScreenshotWindowImages {
                total: 3,
                ..Default::default()
            },
        )]);
        let rows = build_rows(
            &visits,
            &photos,
            &HashSet::new(),
            "",
            Density::Standard.limits(),
        );
        let shown: Vec<String> = rows
            .iter()
            .map(|row| match row {
                JourneyRow::Day {
                    day_key,
                    worlds,
                    photos,
                    ..
                } => format!("{day_key} {worlds} {photos}"),
                JourneyRow::Visit { view, last, .. } => {
                    format!("{} {last}", view.visit.location)
                }
                JourneyRow::More => "more".into(),
            })
            .collect();
        assert_eq!(
            shown,
            [
                "2024-03-05 2 3",
                "wrld_c false",
                "wrld_b true",
                "2024-03-04 1 0",
                "wrld_a true",
                "more"
            ]
        );
        let keys: HashSet<SharedString> = rows.iter().map(|r| r.key(7, false)).collect();
        assert_eq!(keys.len(), rows.len());
        assert_ne!(rows[5].key(7, false), rows[5].key(14, false));
    }
}
