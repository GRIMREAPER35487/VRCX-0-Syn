use std::sync::Arc;
use std::time::{Duration, Instant};

use vrcx_0_application::remote::VrchatRequestPort;
use vrcx_0_application::social::{
    MutualGraphFetchRuntime, MutualGraphFetchStartInput, MutualGraphFetchStatus,
};
use vrcx_0_contracts::feed::{FeedRowOutput, FeedRowsQueryInput};
use vrcx_0_contracts::social_aggregates as social;
use vrcx_0_contracts::FavoriteRow;
use vrcx_0_core::{FavoriteEntityKind, OwnerId};
use vrcx_0_mcp::{
    McpActivityQueryPort, McpChatboxPort, McpFavoritesQueryPort, McpFeedQueryPort,
    McpFriendCurrent, McpFriendLocalDataPort, McpFriendMemo, McpFuture, McpInterruptCheck,
    McpLocalModeration, McpMemoSave, McpMutualGraphMeta, McpMutualGraphPort, McpOwnContentPort,
    McpPlaySpan, McpScreenshotQueryPort, McpSocialHistoryQueryPort, McpWorldLookupPort,
};
use vrcx_0_persistence::{
    activity_page, favorites, friends, local_moderation, memos, social_aggregates, DatabaseService,
};

pub(crate) struct DesktopMcpScreenshotAdapter {
    db_path: std::path::PathBuf,
    directories: vrcx_0_outbound_adapters::screenshots::ScreenshotDirectories,
    cache: std::sync::OnceLock<vrcx_0_persistence::screenshot_cache::MetadataCacheDb>,
}

impl DesktopMcpScreenshotAdapter {
    pub(crate) fn new(
        db_path: std::path::PathBuf,
        directories: vrcx_0_outbound_adapters::screenshots::ScreenshotDirectories,
    ) -> Self {
        Self {
            db_path,
            directories,
            cache: std::sync::OnceLock::new(),
        }
    }

    fn cache(
        &self,
    ) -> vrcx_0_application_core::Result<&vrcx_0_persistence::screenshot_cache::MetadataCacheDb>
    {
        if let Some(cache) = self.cache.get() {
            return Ok(cache);
        }
        let cache = vrcx_0_persistence::screenshot_cache::MetadataCacheDb::new(&self.db_path)?;
        Ok(self.cache.get_or_init(|| cache))
    }
}

impl McpScreenshotQueryPort for DesktopMcpScreenshotAdapter {
    fn query(
        &self,
        filter: &vrcx_0_core::screenshots::ScreenshotFilter,
        limit: i64,
    ) -> vrcx_0_application_core::Result<vrcx_0_core::screenshots::ScreenshotQueryResult> {
        Ok(self.cache()?.query_screenshots_for_roots(
            &self.directories.paths(),
            filter,
            Some(limit),
        )?)
    }

    fn people(
        &self,
        filter: &vrcx_0_core::screenshots::ScreenshotFilter,
        limit: i64,
    ) -> vrcx_0_application_core::Result<Vec<vrcx_0_core::screenshots::ScreenshotFacet>> {
        Ok(self
            .cache()?
            .screenshot_people_for_roots(&self.directories.paths(), filter, limit)?)
    }

    fn worlds(
        &self,
        filter: &vrcx_0_core::screenshots::ScreenshotFilter,
        limit: i64,
    ) -> vrcx_0_application_core::Result<Vec<vrcx_0_core::screenshots::ScreenshotFacet>> {
        Ok(self
            .cache()?
            .screenshot_worlds_for_roots(&self.directories.paths(), filter, limit)?)
    }

    fn months(
        &self,
        filter: &vrcx_0_core::screenshots::ScreenshotFilter,
        utc_offset_minutes: i64,
        limit: i64,
    ) -> vrcx_0_application_core::Result<Vec<vrcx_0_core::screenshots::ScreenshotFacet>> {
        Ok(self.cache()?.screenshot_months_for_roots(
            &self.directories.paths(),
            filter,
            utc_offset_minutes,
            limit,
        )?)
    }
}

pub(crate) struct DesktopMcpWorldLookupAdapter {
    world_cache: Arc<vrcx_0_application_core::WorldCache>,
    auth_scope: vrcx_0_application_core::RuntimeAuthScope,
}

impl DesktopMcpWorldLookupAdapter {
    pub(crate) fn new(
        world_cache: Arc<vrcx_0_application_core::WorldCache>,
        auth_scope: vrcx_0_application_core::RuntimeAuthScope,
    ) -> Self {
        Self {
            world_cache,
            auth_scope,
        }
    }
}

impl McpWorldLookupPort for DesktopMcpWorldLookupAdapter {
    fn world(
        &self,
        world_id: String,
    ) -> McpFuture<'_, vrcx_0_application_core::Result<Option<serde_json::Value>>> {
        Box::pin(async move {
            let endpoint = self.auth_scope.snapshot().endpoint;
            let response = self
                .world_cache
                .get(&endpoint, &world_id, false, true)
                .await?;
            if !(200..=299).contains(&response.status) {
                return Err(vrcx_0_application_core::Error::Custom(format!(
                    "VRChat returned HTTP {}",
                    response.status
                )));
            }
            Ok(serde_json::from_str(&response.data).ok())
        })
    }
}

/// The signed-in user's profile and uploads, through the same runtimes the
/// app's own avatar and world pages use.
pub(crate) struct DesktopMcpOwnContentAdapter {
    avatars: crate::avatar::DesktopAvatarRuntime,
    worlds: vrcx_0_application::remote::WorldRemoteRuntime,
    realtime: Arc<vrcx_0_application_realtime::RealtimeHostRuntime>,
    web: Arc<vrcx_0_application_core::WebClient>,
    auth_scope: vrcx_0_application_core::RuntimeAuthScope,
}

/// The own profile page as last read, kept for [`OWN_PROFILE_TTL`] so that
/// repeated questions do not repeat the request (also after a failure).
struct OwnProfileRead {
    user_id: String,
    endpoint: String,
    read_at: Instant,
    result: Result<serde_json::Value, String>,
}

const OWN_PROFILE_TTL: Duration = Duration::from_secs(60);

static OWN_PROFILE: tokio::sync::Mutex<Option<OwnProfileRead>> =
    tokio::sync::Mutex::const_new(None);

impl DesktopMcpOwnContentAdapter {
    pub(crate) fn new(
        avatars: crate::avatar::DesktopAvatarRuntime,
        worlds: vrcx_0_application::remote::WorldRemoteRuntime,
        realtime: Arc<vrcx_0_application_realtime::RealtimeHostRuntime>,
        web: Arc<vrcx_0_application_core::WebClient>,
        auth_scope: vrcx_0_application_core::RuntimeAuthScope,
    ) -> Self {
        Self {
            avatars,
            worlds,
            realtime,
            web,
            auth_scope,
        }
    }

    async fn read_own_profile(
        &self,
        endpoint: &str,
        user_id: &str,
    ) -> vrcx_0_application_core::Result<serde_json::Value> {
        let (_, request) = vrcx_0_vrchat_protocol::users::profile_get_input(
            endpoint.to_string(),
            user_id.to_string(),
            true,
        )
        .map_err(|error| vrcx_0_application_core::Error::Custom(error.to_string()))?;
        let response = vrcx_0_outbound_adapters::VrchatRequestAdapter::new(Arc::clone(&self.web))
            .send(request, vrcx_0_contracts::vrchat_api::VrchatScope::Vrchat)
            .await?;
        if !(200..=299).contains(&response.status) {
            return Err(vrcx_0_application_core::Error::Custom(format!(
                "VRChat returned HTTP {}",
                response.status
            )));
        }
        serde_json::from_str(&response.data).map_err(vrcx_0_application_core::Error::Json)
    }
}

/// Pages of `/worlds?userId=` at most: 1,000 worlds.
const OWN_WORLD_PAGES: i32 = 10;
const OWN_WORLD_PAGE_SIZE: i32 = 100;

impl McpOwnContentPort for DesktopMcpOwnContentAdapter {
    fn current_user(&self) -> Option<serde_json::Value> {
        self.realtime
            .current_user_snapshot()
            .filter(serde_json::Value::is_object)
    }

    fn my_profile(
        &self,
        user_id: String,
    ) -> McpFuture<'_, vrcx_0_application_core::Result<serde_json::Value>> {
        Box::pin(async move {
            let account_changed =
                || vrcx_0_application_core::Error::Custom("The signed-in account changed.".into());
            let scope = self.auth_scope.snapshot();
            if scope.current_user_id != user_id {
                return Err(account_changed());
            }
            // Held over the request so that calls at once send only one.
            let mut last = OWN_PROFILE.lock().await;
            if let Some(read) = last.as_ref().filter(|read| {
                read.user_id == user_id
                    && read.endpoint == scope.endpoint
                    && read.read_at.elapsed() < OWN_PROFILE_TTL
            }) {
                return read
                    .result
                    .clone()
                    .map_err(vrcx_0_application_core::Error::Custom);
            }
            let result = self
                .read_own_profile(&scope.endpoint, &user_id)
                .await
                .map_err(|error| error.to_string());
            if self.auth_scope.snapshot().current_user_id != user_id {
                return Err(account_changed());
            }
            *last = Some(OwnProfileRead {
                user_id,
                endpoint: scope.endpoint.clone(),
                read_at: Instant::now(),
                result: result.clone(),
            });
            result.map_err(vrcx_0_application_core::Error::Custom)
        })
    }

    fn my_avatars(&self) -> McpFuture<'_, vrcx_0_application_core::Result<Vec<serde_json::Value>>> {
        Box::pin(async move {
            self.avatars
                .my_avatars(vrcx_0_application::avatars::MyAvatarsInput {
                    current_avatar_id: String::new(),
                    previous_avatar_swap_time: 0.,
                })
                .await
                .map_err(|error| vrcx_0_application_core::Error::Custom(error.to_string()))
        })
    }

    fn my_worlds(
        &self,
        user_id: String,
    ) -> McpFuture<'_, vrcx_0_application_core::Result<Vec<serde_json::Value>>> {
        use vrcx_0_contracts::vrchat_requests::{QueryOrder, ReleaseStatusFilter, WorldSearchSort};
        Box::pin(async move {
            let mut worlds = Vec::new();
            for page in 0..OWN_WORLD_PAGES {
                let response = self
                    .worlds
                    .list_by_user(
                        user_id.clone(),
                        OWN_WORLD_PAGE_SIZE,
                        page * OWN_WORLD_PAGE_SIZE,
                        WorldSearchSort::Updated,
                        QueryOrder::Descending,
                        ReleaseStatusFilter::All,
                    )
                    .await?;
                if !(200..=299).contains(&response.status) {
                    return Err(vrcx_0_application_core::Error::Custom(format!(
                        "VRChat returned HTTP {}",
                        response.status
                    )));
                }
                let rows: Vec<serde_json::Value> =
                    serde_json::from_str(&response.data).unwrap_or_default();
                let full = rows.len() as i32 >= OWN_WORLD_PAGE_SIZE;
                worlds.extend(rows.into_iter().filter(serde_json::Value::is_object));
                if !full {
                    break;
                }
            }
            Ok(worlds)
        })
    }

    fn update_avatar(
        &self,
        avatar_id: String,
        name: Option<String>,
        description: Option<String>,
    ) -> McpFuture<'_, vrcx_0_application_core::Result<serde_json::Value>> {
        Box::pin(async move {
            let request = vrcx_0_contracts::vrchat_requests::AvatarUpdateRequest {
                id: avatar_id.clone(),
                name,
                description,
                primary_style: None,
                secondary_style: None,
                tags: None,
                release_status: None,
            };
            let response = self
                .avatars
                .save(avatar_id, request)
                .await
                .map_err(|error| vrcx_0_application_core::Error::Custom(error.to_string()))?;
            if !(200..=299).contains(&response.status) {
                return Err(vrcx_0_application_core::Error::Custom(format!(
                    "VRChat returned HTTP {}",
                    response.status
                )));
            }
            Ok(serde_json::from_str(&response.data).unwrap_or(serde_json::Value::Null))
        })
    }
}

pub(crate) struct DesktopMcpMutualGraphAdapter {
    runtime: MutualGraphFetchRuntime,
    db: Arc<DatabaseService>,
    web: Arc<vrcx_0_application_core::WebClient>,
    auth_scope: vrcx_0_application_core::RuntimeAuthScope,
    tasks: vrcx_0_application_core::TaskSupervisor,
}

impl DesktopMcpMutualGraphAdapter {
    pub(crate) fn new(
        runtime: MutualGraphFetchRuntime,
        db: Arc<DatabaseService>,
        web: Arc<vrcx_0_application_core::WebClient>,
        auth_scope: vrcx_0_application_core::RuntimeAuthScope,
        tasks: vrcx_0_application_core::TaskSupervisor,
    ) -> Self {
        Self {
            runtime,
            db,
            web,
            auth_scope,
            tasks,
        }
    }
}

impl McpMutualGraphPort for DesktopMcpMutualGraphAdapter {
    fn status(&self) -> MutualGraphFetchStatus {
        self.runtime.status()
    }

    fn snapshot_meta(
        &self,
        owner_user_id: OwnerId,
    ) -> vrcx_0_application_core::Result<Vec<McpMutualGraphMeta>> {
        vrcx_0_persistence::mutual_graph::mutual_graph_snapshot_get(
            self.db.as_ref(),
            owner_user_id.to_string(),
        )
        .map(|snapshot| {
            snapshot
                .meta
                .into_iter()
                .map(|meta| McpMutualGraphMeta {
                    friend_id: meta.friend_id,
                    last_fetched_at: meta.last_fetched_at,
                    opted_out: meta.opted_out,
                    total_count: meta.total_count.map(|count| count as usize),
                })
                .collect()
        })
        .map_err(Into::into)
    }

    fn start(
        &self,
        input: MutualGraphFetchStartInput,
    ) -> vrcx_0_application_core::Result<MutualGraphFetchStatus> {
        self.runtime.start_partial(
            input,
            Arc::new(vrcx_0_outbound_adapters::LocalMutualGraphStore::new(
                Arc::clone(&self.db),
            )),
            Arc::new(vrcx_0_outbound_adapters::VrchatRequestAdapter::new(
                Arc::clone(&self.web),
            )),
            self.auth_scope.clone(),
            self.tasks.clone(),
        )
    }
}

pub(crate) struct DesktopMcpActivityQueryAdapter {
    db: Arc<DatabaseService>,
}

impl DesktopMcpActivityQueryAdapter {
    pub(crate) fn new(db: Arc<DatabaseService>) -> Self {
        Self { db }
    }
}

impl McpActivityQueryPort for DesktopMcpActivityQueryAdapter {
    fn copresence_summary(
        &self,
        input: social::CopresenceSummaryInput,
    ) -> vrcx_0_application_core::Result<social::CopresenceSummaryOutput> {
        social_aggregates::get_copresence_summary(self.db.as_ref(), input).map_err(Into::into)
    }

    fn friend_activity_pattern(
        &self,
        input: social::FriendActivityPatternInput,
    ) -> vrcx_0_application_core::Result<social::FriendActivityPatternOutput> {
        social_aggregates::get_friend_activity_pattern(self.db.as_ref(), input).map_err(Into::into)
    }

    fn search_worlds_visited(
        &self,
        owner_user_id: &OwnerId,
        input: social::SearchWorldsVisitedInput,
    ) -> vrcx_0_application_core::Result<social::SearchWorldsVisitedOutput> {
        social_aggregates::search_worlds_visited(self.db.as_ref(), owner_user_id, input)
            .map_err(Into::into)
    }

    fn top_visited_worlds(
        &self,
        owner_user_id: &OwnerId,
        input: social::TopVisitedWorldsInput,
    ) -> vrcx_0_application_core::Result<Vec<social::TopVisitedWorldRow>> {
        social_aggregates::top_visited_worlds(self.db.as_ref(), owner_user_id, input)
            .map_err(Into::into)
    }

    fn world_visit_history(
        &self,
        owner_user_id: &OwnerId,
        world_id: &str,
        recent_limit: i64,
    ) -> vrcx_0_application_core::Result<social::WorldVisitHistory> {
        social_aggregates::world_visit_history(
            self.db.as_ref(),
            owner_user_id,
            world_id,
            recent_limit,
        )
        .map_err(Into::into)
    }

    fn find_visited_worlds(
        &self,
        owner_user_id: &OwnerId,
        name: &str,
        limit: i64,
    ) -> vrcx_0_application_core::Result<Vec<social::VisitedWorldMatch>> {
        social_aggregates::find_visited_worlds(self.db.as_ref(), owner_user_id, name, limit)
            .map_err(Into::into)
    }

    fn fading_friends(
        &self,
        input: social::FadingFriendsInput,
    ) -> vrcx_0_application_core::Result<social::FadingFriendsOutput> {
        social_aggregates::get_fading_friends(self.db.as_ref(), input).map_err(Into::into)
    }

    fn best_time_to_play(
        &self,
        input: social::BestTimeToPlayInput,
    ) -> vrcx_0_application_core::Result<social::BestTimeToPlayOutput> {
        social_aggregates::get_best_time_to_play(self.db.as_ref(), input).map_err(Into::into)
    }

    fn recall_encounter(
        &self,
        input: social::RecallEncounterInput,
    ) -> vrcx_0_application_core::Result<social::RecallEncounterOutput> {
        social_aggregates::recall_encounter(self.db.as_ref(), input).map_err(Into::into)
    }

    fn visit_timeline(
        &self,
        input: social::VisitTimelineInput,
    ) -> vrcx_0_application_core::Result<social::VisitTimelineOutput> {
        social_aggregates::get_visit_timeline(self.db.as_ref(), input).map_err(Into::into)
    }

    fn friend_log(
        &self,
        input: social::FriendLogInput,
    ) -> vrcx_0_application_core::Result<social::FriendLogOutput> {
        social_aggregates::get_friend_log(self.db.as_ref(), input).map_err(Into::into)
    }

    fn play_spans(
        &self,
        owner_user_id: &OwnerId,
        from_ms: Option<i64>,
        to_ms: i64,
        open_location: Option<&str>,
    ) -> vrcx_0_application_core::Result<Vec<McpPlaySpan>> {
        activity_page::read_play_spans(
            self.db.as_ref(),
            owner_user_id,
            from_ms,
            to_ms,
            open_location,
        )
        .map(|spans| {
            spans
                .into_iter()
                .map(|span| McpPlaySpan {
                    start: span.start_ms,
                    end: span.end_ms,
                })
                .collect()
        })
        .map_err(Into::into)
    }
}

pub(crate) struct DesktopMcpSocialHistoryQueryAdapter {
    db: Arc<DatabaseService>,
}

impl DesktopMcpSocialHistoryQueryAdapter {
    pub(crate) fn new(db: Arc<DatabaseService>) -> Self {
        Self { db }
    }
}

impl McpSocialHistoryQueryPort for DesktopMcpSocialHistoryQueryAdapter {
    fn resolve_user(
        &self,
        input: social::ResolveUserInput,
    ) -> vrcx_0_application_core::Result<social::ResolveUserOutput> {
        social_aggregates::resolve_user_by_name(self.db.as_ref(), input).map_err(Into::into)
    }

    fn friend_changes(
        &self,
        input: social::FriendChangesInput,
    ) -> vrcx_0_application_core::Result<social::FriendChangesOutput> {
        social_aggregates::get_friend_changes(self.db.as_ref(), input).map_err(Into::into)
    }

    fn friend_log_first_created_at(
        &self,
        owner_user_id: &OwnerId,
        target_user_id: &str,
        kind: &str,
    ) -> vrcx_0_application_core::Result<Option<String>> {
        social_aggregates::get_friend_log_first_created_at(
            self.db.as_ref(),
            owner_user_id,
            target_user_id,
            kind,
        )
        .map_err(Into::into)
    }

    fn social_graph(
        &self,
        input: social::SocialGraphInput,
    ) -> vrcx_0_application_core::Result<social::SocialGraphOutput> {
        social_aggregates::get_social_graph(self.db.as_ref(), input).map_err(Into::into)
    }

    fn friend_circles(
        &self,
        input: social::FriendCirclesInput,
    ) -> vrcx_0_application_core::Result<social::FriendCirclesOutput> {
        social_aggregates::get_friend_circles(self.db.as_ref(), input).map_err(Into::into)
    }

    fn companions_of(
        &self,
        input: social::CompanionsOfInput,
    ) -> vrcx_0_application_core::Result<social::CompanionsOfOutput> {
        social_aggregates::get_companions_of(self.db.as_ref(), input).map_err(Into::into)
    }

    fn invite_history(
        &self,
        input: social::InviteHistoryInput,
    ) -> vrcx_0_application_core::Result<social::InviteHistoryOutput> {
        social_aggregates::get_invite_history(self.db.as_ref(), input).map_err(Into::into)
    }
}

pub(crate) struct DesktopMcpFriendLocalDataAdapter {
    db: Arc<DatabaseService>,
}

impl DesktopMcpFriendLocalDataAdapter {
    pub(crate) fn new(db: Arc<DatabaseService>) -> Self {
        Self { db }
    }
}

impl McpFriendLocalDataPort for DesktopMcpFriendLocalDataAdapter {
    fn stored_profile_bio(
        &self,
        owner_user_id: OwnerId,
        user_id: &str,
    ) -> vrcx_0_application_core::Result<Option<String>> {
        vrcx_0_persistence::profile_bio::profile_bio_get(self.db.as_ref(), &owner_user_id, user_id)
            .map(|record| record.map(|record| record.bio))
            .map_err(Into::into)
    }

    fn memo_get_user(
        &self,
        user_id: String,
    ) -> vrcx_0_application_core::Result<Option<McpFriendMemo>> {
        memos::memo_get_user(self.db.as_ref(), user_id)
            .map(|row| row.map(friend_memo))
            .map_err(Into::into)
    }

    fn memo_list_users_page(
        &self,
        limit: i64,
        cursor: Option<(&str, &str)>,
    ) -> vrcx_0_application_core::Result<Vec<McpFriendMemo>> {
        memos::memo_list_users_page(self.db.as_ref(), limit, cursor)
            .map(|rows| rows.into_iter().map(friend_memo).collect())
            .map_err(Into::into)
    }

    fn memo_count_users(&self) -> vrcx_0_application_core::Result<usize> {
        memos::memo_count_users(self.db.as_ref()).map_err(Into::into)
    }

    fn friend_display_names(
        &self,
        owner_user_id: OwnerId,
        user_ids: &[String],
    ) -> vrcx_0_application_core::Result<std::collections::HashMap<String, String>> {
        friends::friend_display_names(self.db.as_ref(), owner_user_id, user_ids).map_err(Into::into)
    }

    fn memo_save_user(
        &self,
        user_id: String,
        memo: String,
    ) -> vrcx_0_application_core::Result<McpMemoSave> {
        memos::memo_save_user(self.db.as_ref(), user_id, memo)
            .map(|saved| McpMemoSave {
                entity_id: saved.entity_id,
                edited_at: saved.edited_at,
                memo: saved.memo,
            })
            .map_err(Into::into)
    }

    fn local_moderation_get(
        &self,
        owner_user_id: OwnerId,
        user_id: String,
    ) -> vrcx_0_application_core::Result<Option<McpLocalModeration>> {
        local_moderation::local_moderation_get(self.db.as_ref(), owner_user_id, user_id)
            .map(|row| {
                row.map(|row| McpLocalModeration {
                    user_id: row.user_id,
                    updated_at: row.updated_at,
                    display_name: row.display_name,
                    block: row.block,
                    mute: row.mute,
                })
            })
            .map_err(Into::into)
    }

    fn friend_current_list(
        &self,
        owner_user_id: OwnerId,
    ) -> vrcx_0_application_core::Result<Vec<McpFriendCurrent>> {
        friends::friend_log_current_list(self.db.as_ref(), owner_user_id.to_string())
            .map(|rows| {
                rows.into_iter()
                    .map(|row| McpFriendCurrent {
                        user_id: row.user_id,
                        display_name: row.display_name,
                        trust_level: row.trust_level,
                        friend_number: row.friend_number,
                    })
                    .collect()
            })
            .map_err(Into::into)
    }
}

fn friend_memo(row: vrcx_0_contracts::memos::UserMemoOutput) -> McpFriendMemo {
    McpFriendMemo {
        user_id: row.user_id,
        edited_at: row.edited_at,
        memo: row.memo,
    }
}

pub(crate) struct DesktopMcpFavoritesQueryAdapter {
    db: Arc<DatabaseService>,
}

impl DesktopMcpFavoritesQueryAdapter {
    pub(crate) fn new(db: Arc<DatabaseService>) -> Self {
        Self { db }
    }
}

impl McpFavoritesQueryPort for DesktopMcpFavoritesQueryAdapter {
    fn favorite_list(
        &self,
        owner_user_id: &OwnerId,
        kind: FavoriteEntityKind,
    ) -> vrcx_0_application_core::Result<Vec<FavoriteRow>> {
        favorites::favorite_list(self.db.as_ref(), Some(owner_user_id), kind).map_err(Into::into)
    }
}

pub(crate) struct DesktopMcpFeedQueryAdapter {
    db: Arc<DatabaseService>,
}

impl DesktopMcpFeedQueryAdapter {
    pub(crate) fn new(db: Arc<DatabaseService>) -> Self {
        Self { db }
    }
}

impl McpFeedQueryPort for DesktopMcpFeedQueryAdapter {
    fn feed_rows_interruptible(
        &self,
        input: FeedRowsQueryInput,
        should_interrupt: McpInterruptCheck,
    ) -> vrcx_0_application_core::Result<Vec<FeedRowOutput>> {
        vrcx_0_persistence::feed::feed_rows_query_interruptible(
            self.db.as_ref(),
            input,
            move || should_interrupt(),
        )
        .map_err(Into::into)
    }
}

pub(crate) struct DesktopMcpChatboxAdapter {
    chatbox: Arc<crate::chatbox::ChatboxRuntime>,
}

impl DesktopMcpChatboxAdapter {
    pub(crate) fn new(chatbox: Arc<crate::chatbox::ChatboxRuntime>) -> Self {
        Self { chatbox }
    }
}

fn chatbox_json(
    value: impl serde::Serialize,
) -> vrcx_0_application_core::Result<serde_json::Value> {
    serde_json::to_value(value).map_err(vrcx_0_application_core::Error::Json)
}

impl McpChatboxPort for DesktopMcpChatboxAdapter {
    fn state(&self) -> vrcx_0_application_core::Result<serde_json::Value> {
        let editor = self.chatbox.editor_state();
        Ok(serde_json::json!({
            "status": self.chatbox.status(),
            "config": editor.config,
            "limits": editor.limits,
            "variables": editor.variables,
            "defaultFormats": editor.default_formats,
        }))
    }

    fn update_config(
        &self,
        config: serde_json::Value,
    ) -> vrcx_0_application_core::Result<serde_json::Value> {
        let config = vrcx_0_application_game::chatbox::ChatboxConfig::from_partial_json(config)
            .map_err(vrcx_0_application_core::Error::Json)?;
        chatbox_json(self.chatbox.set_config(config)?)
    }

    fn send(&self, text: String) -> vrcx_0_application_core::Result<serde_json::Value> {
        chatbox_json(self.chatbox.send_manual(&text)?)
    }

    fn set_afk(&self, afk: bool) -> vrcx_0_application_core::Result<serde_json::Value> {
        self.chatbox.set_manual_afk(afk);
        Ok(serde_json::json!({ "afk": afk }))
    }
}
