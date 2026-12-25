//! The signed-in user's own account: their profile, and the avatars and
//! worlds they uploaded.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{schemars, tool, tool_router};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::server::VrcxMcpServer;

use super::common::{map_vrchat_request_error, require_current_user_id, structured_result};

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;

#[tool_router(router = me_tool_router, vis = "pub(crate)")]
impl VrcxMcpServer {
    #[tool(
        description = "[L1·query] The signed-in user's own VRChat profile: display name, status and status text, bio and links, pronouns, trust rank, age verification, languages, current and home avatar/world ids, join date, last platform and friend count. Use for \"my profile\", \"what's my status\", \"what does my bio say\".",
        annotations(read_only_hint = true)
    )]
    async fn get_my_profile(&self) -> Result<CallToolResult, String> {
        let user_id = require_current_user_id(&self.runtime)?;
        let user = self
            .runtime
            .own_content
            .current_user()
            .ok_or("The current user's profile is not loaded yet.")?;
        let page = self
            .runtime
            .own_content
            .my_profile(user_id.to_string())
            .await
            .map_err(map_vrchat_request_error);
        structured_result(profile(&user, page))
    }

    #[tool(
        description = "[L1·query] The avatars the signed-in user uploaded (any release status): name, description, public/private, platforms, performance ratings, version, created/updated dates, and which one is worn now. Filter by a name/description fragment or release status; sort by updated, created or name. Use for \"my avatars\", \"avatars I made/uploaded\", \"which of my avatars are public\".",
        annotations(read_only_hint = true)
    )]
    async fn get_my_avatars(
        &self,
        Parameters(input): Parameters<MyUploadsParams>,
    ) -> Result<CallToolResult, String> {
        require_current_user_id(&self.runtime)?;
        let current = self
            .runtime
            .own_content
            .current_user()
            .map(|user| text(&user, "currentAvatar"))
            .unwrap_or_default();
        let rows = self
            .runtime
            .own_content
            .my_avatars()
            .await
            .map_err(map_vrchat_request_error)?;
        let rows = select(rows, &input);
        let total = rows.total;
        let avatars: Vec<_> = rows.items.iter().map(|row| avatar(row, &current)).collect();
        structured_result(MyAvatarsOutput {
            summary: summary("avatar", total, avatars.len()),
            total,
            avatars,
        })
    }

    #[tool(
        description = "[L1·query] The worlds the signed-in user uploaded (any release status): name, description, public/private, capacity, visits, favorites, popularity, heat, players now, author tags, platforms, publication and update dates. Filter by a name/description fragment or release status; sort by updated, created, name, visits or favorites. Use for \"my worlds\", \"worlds I made/uploaded\", \"how are my worlds doing\".",
        annotations(read_only_hint = true)
    )]
    async fn get_my_worlds(
        &self,
        Parameters(input): Parameters<MyUploadsParams>,
    ) -> Result<CallToolResult, String> {
        let user_id = require_current_user_id(&self.runtime)?;
        let rows = self
            .runtime
            .own_content
            .my_worlds(user_id.as_str().to_string())
            .await
            .map_err(map_vrchat_request_error)?;
        let rows = select(rows, &input);
        let total = rows.total;
        let worlds: Vec<_> = rows.items.iter().map(world).collect();
        structured_result(MyWorldsOutput {
            summary: summary("world", total, worlds.len()),
            total,
            worlds,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, schemars::JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ReleaseStatusParam {
    #[default]
    All,
    Public,
    Private,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, schemars::JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum UploadSortParam {
    #[default]
    Updated,
    Created,
    Name,
    /// Worlds only; avatars fall back to updated.
    Visits,
    /// Worlds only; avatars fall back to updated.
    Favorites,
}

#[derive(Clone, Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct MyUploadsParams {
    /// A case-insensitive fragment of the name or description.
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    release_status: ReleaseStatusParam,
    #[serde(default)]
    sort: UploadSortParam,
    /// At most this many rows (default 50, max 200).
    #[serde(default)]
    limit: Option<usize>,
}

struct Selected {
    total: usize,
    items: Vec<Value>,
}

/// Filters, sorts (newest or largest first, names A-Z) and limits `rows`.
fn select(rows: Vec<Value>, input: &MyUploadsParams) -> Selected {
    let query = input
        .query
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(str::to_lowercase);
    let mut items: Vec<Value> = rows
        .into_iter()
        .filter(|row| match input.release_status {
            ReleaseStatusParam::All => true,
            ReleaseStatusParam::Public => text(row, "releaseStatus") == "public",
            ReleaseStatusParam::Private => text(row, "releaseStatus") != "public",
        })
        .filter(|row| {
            query.as_ref().is_none_or(|q| {
                text(row, "name").to_lowercase().contains(q)
                    || text(row, "description").to_lowercase().contains(q)
            })
        })
        .collect();
    // Newest update first; a stable sort on top keeps that among ties
    // (avatars have no visits or favourites, so those sorts leave it).
    items.sort_by_key(|row| std::cmp::Reverse(text(row, "updated_at")));
    match input.sort {
        UploadSortParam::Updated => {}
        UploadSortParam::Name => items.sort_by_key(|row| text(row, "name").to_lowercase()),
        UploadSortParam::Created => {
            items.sort_by_key(|row| std::cmp::Reverse(text(row, "created_at")))
        }
        UploadSortParam::Visits => items.sort_by_key(|row| std::cmp::Reverse(int(row, "visits"))),
        UploadSortParam::Favorites => {
            items.sort_by_key(|row| std::cmp::Reverse(int(row, "favorites")))
        }
    }
    let total = items.len();
    items.truncate(input.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT));
    Selected { total, items }
}

fn summary(kind: &str, total: usize, shown: usize) -> String {
    match total {
        0 => format!("No uploaded {kind}s match."),
        _ if shown < total => format!("{total} uploaded {kind}s match; showing {shown}."),
        _ => format!("{total} uploaded {kind}s match."),
    }
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn opt_text(value: &Value, key: &str) -> Option<String> {
    Some(text(value, key)).filter(|t| !t.is_empty())
}

fn int(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or_default()
}

fn opt_int(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(Value::as_i64)
}

fn tags(value: &Value) -> Vec<String> {
    value
        .get("tags")
        .and_then(Value::as_array)
        .map(|tags| {
            tags.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// `unityPackages[].platform`, as the app names them, once each.
fn platforms(value: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for package in value
        .get("unityPackages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = match package.get("platform").and_then(Value::as_str) {
            Some("standalonewindows") => "PC",
            Some("android") => "Android",
            Some("ios") => "iOS",
            Some(other) if !other.is_empty() => other,
            _ => continue,
        };
        if !out.iter().any(|p| p == name) {
            out.push(name.to_string());
        }
    }
    out
}

/// `unityPackages[].performanceRating` per platform.
fn performance(value: &Value) -> Vec<PlatformRating> {
    let mut out: Vec<PlatformRating> = Vec::new();
    for package in value
        .get("unityPackages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (Some(platform), Some(rating)) = (
            package.get("platform").and_then(Value::as_str),
            package
                .get("performanceRating")
                .and_then(Value::as_str)
                .filter(|r| !r.is_empty() && *r != "None"),
        ) else {
            continue;
        };
        let platform = match platform {
            "standalonewindows" => "PC",
            "android" => "Android",
            "ios" => "iOS",
            other => other,
        };
        if !out.iter().any(|r| r.platform == platform) {
            out.push(PlatformRating {
                platform: platform.to_string(),
                rating: rating.to_string(),
            });
        }
    }
    out
}

/// The app's trust rank names (`system_trust_*` tags).
fn trust_rank(tags: &[String]) -> &'static str {
    let has = |tag: &str| tags.iter().any(|t| t == tag);
    if has("system_trust_veteran") {
        "Trusted User"
    } else if has("system_trust_trusted") {
        "Known User"
    } else if has("system_trust_known") {
        "User"
    } else if has("system_trust_basic") {
        "New User"
    } else {
        "Visitor"
    }
}

fn links(value: &Value) -> Option<Vec<String>> {
    let links = value.get("bioLinks")?.as_array()?;
    Some(
        links
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

/// `user` is the `auth/user` object; bio and links come from the profile
/// `page`. When the page was not read they are left out (unknown) unless
/// the session already holds them.
fn profile(user: &Value, page: Result<Value, String>) -> MyProfile {
    let tags = tags(user);
    let page = page.and_then(|page| {
        if page.get("bio").is_some_and(Value::is_string) {
            Ok(page)
        } else {
            Err("the reply had no bio field".to_string())
        }
    });
    let (bio, bio_links, pronouns, bio_note) = match &page {
        Ok(page) => (
            Some(text(page, "bio")),
            Some(links(page).unwrap_or_default()),
            opt_text(page, "pronouns").or_else(|| opt_text(user, "pronouns")),
            None,
        ),
        Err(error) => (
            opt_text(user, "bio"),
            links(user),
            opt_text(user, "pronouns"),
            Some(format!(
                "The profile page could not be read ({error}). A missing bio or bioLinks is unknown, not empty."
            )),
        ),
    };
    MyProfile {
        user_id: text(user, "id"),
        display_name: text(user, "displayName"),
        username: opt_text(user, "username"),
        status: opt_text(user, "status"),
        status_description: opt_text(user, "statusDescription"),
        bio,
        bio_links,
        bio_note,
        pronouns,
        trust_rank: trust_rank(&tags).to_string(),
        age_verified: user
            .get("ageVerified")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        languages: tags
            .iter()
            .filter_map(|t| t.strip_prefix("language_"))
            .map(str::to_string)
            .collect(),
        current_avatar_id: opt_text(user, "currentAvatar"),
        fallback_avatar_id: opt_text(user, "fallbackAvatar"),
        home_world_id: opt_text(user, "homeLocation"),
        date_joined: opt_text(user, "date_joined"),
        last_platform: opt_text(user, "last_platform"),
        friend_count: user.get("friends").and_then(Value::as_array).map(Vec::len),
        has_vrc_plus: tags.iter().any(|t| t == "system_supporter"),
    }
}

fn avatar(row: &Value, current: &str) -> MyAvatar {
    let id = text(row, "id");
    MyAvatar {
        is_current: !current.is_empty() && id == current,
        id,
        name: text(row, "name"),
        description: opt_text(row, "description"),
        release_status: text(row, "releaseStatus"),
        platforms: platforms(row),
        performance: performance(row),
        version: opt_int(row, "version"),
        created_at: opt_text(row, "created_at"),
        updated_at: opt_text(row, "updated_at"),
    }
}

fn world(row: &Value) -> MyWorld {
    let favorites = int(row, "favorites");
    let visits = int(row, "visits");
    MyWorld {
        id: text(row, "id"),
        name: text(row, "name"),
        description: opt_text(row, "description"),
        release_status: text(row, "releaseStatus"),
        capacity: opt_int(row, "capacity"),
        recommended_capacity: opt_int(row, "recommendedCapacity"),
        visits,
        favorites,
        favorite_rate_percent: (visits > 0)
            .then(|| (favorites as f64 / visits as f64 * 1000.).round() / 10.),
        popularity: opt_int(row, "popularity"),
        heat: opt_int(row, "heat"),
        players_now: opt_int(row, "occupants"),
        tags: tags(row)
            .iter()
            .filter_map(|t| t.strip_prefix("author_tag_"))
            .map(str::to_string)
            .collect(),
        platforms: platforms(row),
        publication_date: opt_text(row, "publicationDate").filter(|d| d != "none"),
        labs_publication_date: opt_text(row, "labsPublicationDate").filter(|d| d != "none"),
        created_at: opt_text(row, "created_at"),
        updated_at: opt_text(row, "updated_at"),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MyProfile {
    user_id: String,
    display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    username: Option<String>,
    status: Option<String>,
    status_description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bio: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bio_links: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bio_note: Option<String>,
    pronouns: Option<String>,
    trust_rank: String,
    age_verified: bool,
    languages: Vec<String>,
    current_avatar_id: Option<String>,
    fallback_avatar_id: Option<String>,
    home_world_id: Option<String>,
    date_joined: Option<String>,
    last_platform: Option<String>,
    friend_count: Option<usize>,
    has_vrc_plus: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlatformRating {
    platform: String,
    rating: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MyAvatar {
    id: String,
    name: String,
    description: Option<String>,
    release_status: String,
    is_current: bool,
    platforms: Vec<String>,
    performance: Vec<PlatformRating>,
    version: Option<i64>,
    created_at: Option<String>,
    updated_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MyAvatarsOutput {
    summary: String,
    total: usize,
    avatars: Vec<MyAvatar>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MyWorld {
    id: String,
    name: String,
    description: Option<String>,
    release_status: String,
    capacity: Option<i64>,
    recommended_capacity: Option<i64>,
    visits: i64,
    favorites: i64,
    favorite_rate_percent: Option<f64>,
    popularity: Option<i64>,
    heat: Option<i64>,
    players_now: Option<i64>,
    tags: Vec<String>,
    platforms: Vec<String>,
    publication_date: Option<String>,
    labs_publication_date: Option<String>,
    created_at: Option<String>,
    updated_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MyWorldsOutput {
    summary: String,
    total: usize,
    worlds: Vec<MyWorld>,
}
