//! The gallery's pure logic: `galleryConstants.ts`, `galleryDensity.ts`,
//! `galleryUploadParams.ts`, `galleryBulkDelete.ts`, the file helpers of
//! `inventoryHelpers.ts` (`getLatestFileUrl`, `getUsefulDisplayName`),
//! `currentUserMedia.ts`, `printFavoriteMessages.ts` and the visible-print
//! rules of `GalleryPrintsTab.tsx`.

use std::future::Future;

use serde_json::{json, Value};

// ------------------------------------------------------------ Tabs

/// `GalleryTab`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Gallery,
    Icons,
    Prints,
}

/// `TAB_ORDER`.
pub const TAB_ORDER: [Tab; 3] = [Tab::Gallery, Tab::Icons, Tab::Prints];

/// The count every tab shows after its name (`FILE_TABS[tab].max`).
pub const TAB_MAX: usize = 64;

impl Tab {
    pub fn index(self) -> usize {
        match self {
            Tab::Gallery => 0,
            Tab::Icons => 1,
            Tab::Prints => 2,
        }
    }

    /// `sanitizeGalleryTab`: anything unknown is the first tab.
    pub fn sanitize(value: &str) -> Tab {
        match value {
            "icons" => Tab::Icons,
            "prints" => Tab::Prints,
            _ => Tab::Gallery,
        }
    }

    /// The `?tab=` value and the `dialog.gallery_icons.<key>` suffix.
    pub fn key(self) -> &'static str {
        match self {
            Tab::Gallery => "gallery",
            Tab::Icons => "icons",
            Tab::Prints => "prints",
        }
    }

    /// The tab's title (`FILE_TABS[tab].titleKey`, or
    /// `dialog.gallery_icons.<tab>`).
    pub fn title_key(self) -> &'static str {
        match self {
            Tab::Gallery => "dialog.gallery_icons.gallery",
            Tab::Icons => "dialog.gallery_icons.icons",
            Tab::Prints => "dialog.gallery_icons.prints",
        }
    }

    /// `FILE_TABS[tab].tag`: the media file tag the list asks for.
    #[allow(dead_code)]
    pub fn file_tag(self) -> Option<&'static str> {
        match self {
            Tab::Gallery => Some("gallery"),
            Tab::Icons => Some("icon"),
            Tab::Prints => None,
        }
    }

    /// `UPLOAD_ASPECT_RATIOS`: width over height of the cropped upload.
    pub fn upload_aspect(self) -> f64 {
        match self {
            Tab::Gallery => 4. / 3.,
            Tab::Icons => 1.,
            Tab::Prints => 16. / 9.,
        }
    }

    /// `FILE_TABS[tab].aspectClass`: the tile's width over height.
    pub fn tile_aspect(self) -> f32 {
        match self {
            Tab::Gallery => 4. / 3.,
            Tab::Icons => 1.,
            Tab::Prints => PRINT_TILE_ASPECT_RATIO,
        }
    }

    /// The profile field a file tab sets (`profileField`).
    pub fn profile_field(self) -> Option<ProfileField> {
        match self {
            Tab::Gallery => Some(ProfileField::Banner),
            Tab::Icons => Some(ProfileField::UserIcon),
            Tab::Prints => None,
        }
    }
}

/// `PRINT_TILE_ASPECT_RATIO`.
pub const PRINT_TILE_ASPECT_RATIO: f32 = 2048. / 1440.;

/// `tabCounts`: `<loaded>/64`.
pub fn tab_count(loaded: usize) -> String {
    format!("{loaded}/{TAB_MAX}")
}

/// `GalleryUploadTarget`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadTarget {
    Gallery,
    Icons,
    Prints,
    // Inventory has its own upload targets; the Gallery page has no emoji or
    // sticker tab.
    #[allow(dead_code)]
    Emojis,
    #[allow(dead_code)]
    Stickers,
}

impl UploadTarget {
    pub fn from_tab(tab: Tab) -> Self {
        match tab {
            Tab::Gallery => UploadTarget::Gallery,
            Tab::Icons => UploadTarget::Icons,
            Tab::Prints => UploadTarget::Prints,
        }
    }

    /// `UPLOAD_ASPECT_RATIOS[tab] || 1`.
    pub fn aspect(self) -> f64 {
        match self {
            UploadTarget::Gallery => Tab::Gallery.upload_aspect(),
            UploadTarget::Icons => Tab::Icons.upload_aspect(),
            UploadTarget::Prints => Tab::Prints.upload_aspect(),
            UploadTarget::Emojis | UploadTarget::Stickers => 1.,
        }
    }

    /// `canUploadGalleryTarget`: the gallery and icons are free, the rest
    /// need VRC+.
    pub fn allowed(self, vrc_plus: bool) -> bool {
        matches!(self, UploadTarget::Gallery | UploadTarget::Icons) || vrc_plus
    }
}

// ------------------------------------------------------------ Density

/// `GalleryGridDensity`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Density {
    #[default]
    Standard,
    Compact,
    Dense,
}

/// `GALLERY_GRID_DENSITY_OPTIONS`.
pub const DENSITY_OPTIONS: [Density; 3] = [Density::Standard, Density::Compact, Density::Dense];

/// `DENSITY_CONFIGS[density]`, the numbers of its classes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DensityConfig {
    pub file_tile_min_width: f32,
    pub prints_tile_min_width: f32,
    pub tile_grid_gap: f32,
    /// `contentClass` (`gap-2.5 p-3`): the inventory tiles' body.
    pub content_gap: f32,
    pub content_padding: f32,
    /// `metaClass`'s gap.
    pub meta_gap: f32,
    /// `actionsClass`' gap.
    pub actions_gap: f32,
    /// `actionButtonClass`: `h-8 px-2.5`, `h-7 px-2`, `h-7 px-1.5`.
    pub action_button_height: f32,
    pub action_button_padding: f32,
}

impl Density {
    pub fn key(self) -> &'static str {
        match self {
            Density::Standard => "standard",
            Density::Compact => "compact",
            Density::Dense => "dense",
        }
    }

    /// `dialog.gallery_icons.density_options.<value>`.
    pub fn label_key(self) -> &'static str {
        match self {
            Density::Standard => "dialog.gallery_icons.density_options.standard",
            Density::Compact => "dialog.gallery_icons.density_options.compact",
            Density::Dense => "dialog.gallery_icons.density_options.dense",
        }
    }

    pub fn index(self) -> usize {
        DENSITY_OPTIONS.iter().position(|d| *d == self).unwrap_or(0)
    }

    /// `sanitizeGalleryGridDensity`: trimmed, the default for anything
    /// else.
    pub fn sanitize(value: &str) -> Density {
        match value.trim() {
            "compact" => Density::Compact,
            "dense" => Density::Dense,
            _ => Density::Standard,
        }
    }

    /// `getGalleryGridDensityConfig`.
    pub fn config(self) -> DensityConfig {
        match self {
            Density::Standard => DensityConfig {
                file_tile_min_width: 200.,
                prints_tile_min_width: 280.,
                tile_grid_gap: 12.,
                content_gap: 10.,
                content_padding: 12.,
                meta_gap: 4.,
                actions_gap: 6.,
                action_button_height: 32.,
                action_button_padding: 10.,
            },
            Density::Compact => DensityConfig {
                file_tile_min_width: 150.,
                prints_tile_min_width: 210.,
                tile_grid_gap: 10.,
                content_gap: 8.,
                content_padding: 10.,
                meta_gap: 2.,
                actions_gap: 6.,
                action_button_height: 28.,
                action_button_padding: 8.,
            },
            Density::Dense => DensityConfig {
                file_tile_min_width: 120.,
                prints_tile_min_width: 160.,
                tile_grid_gap: 8.,
                content_gap: 6.,
                content_padding: 8.,
                meta_gap: 2.,
                actions_gap: 4.,
                action_button_height: 28.,
                action_button_padding: 6.,
            },
        }
    }

    /// `inventoryGridClass`: the column count at a viewport width
    /// (`grid-cols-2 md:grid-cols-3 xl:grid-cols-4 2xl:grid-cols-5` and
    /// the compact and dense ladders), and its `gap`.
    pub fn inventory_columns(self, viewport_width: f32) -> usize {
        let (base, md, xl, xxl) = match self {
            Density::Standard => (2, 3, 4, 5),
            Density::Compact => (3, 4, 5, 6),
            Density::Dense => (4, 5, 6, 7),
        };
        if viewport_width >= 1536. {
            xxl
        } else if viewport_width >= 1280. {
            xl
        } else if viewport_width >= 768. {
            md
        } else {
            base
        }
    }

    /// The inventory grid's `gap-3`, `gap-2.5`, `gap-2`.
    pub fn inventory_gap(self) -> f32 {
        match self {
            Density::Standard => 12.,
            Density::Compact => 10.,
            Density::Dense => 8.,
        }
    }
}

// ------------------------------------------------------------ Uploads

/// `PRINT_UPLOAD_NOTE_MAX_LENGTH`.
pub const PRINT_NOTE_MAX_LENGTH: usize = 32;

/// `buildPrintUploadParams`: the note cut to 32 characters.
pub fn build_print_upload_params(note: Option<&str>, timestamp: &str) -> (String, String) {
    (
        note.unwrap_or("")
            .chars()
            .take(PRINT_NOTE_MAX_LENGTH)
            .collect(),
        timestamp.to_string(),
    )
}

/// `getLocalTimestampString`: the local time as `YYYY-MM-DDTHH:MM:SS`.
pub fn local_timestamp() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// `MAX_IMAGE_UPLOAD_BYTES`.
pub const MAX_IMAGE_UPLOAD_BYTES: u64 = 20_000_000;

/// Why a picked file is refused (`validateImageUploadFile`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageProblem {
    TooLarge,
    NotImage,
}

impl ImageProblem {
    /// `validateImageFile`'s toast.
    pub fn message_key(self) -> &'static str {
        match self {
            ImageProblem::TooLarge => "message.file.too_large",
            ImageProblem::NotImage => "message.file.not_image",
        }
    }
}

/// `validateImageUploadFile` by file name: below the limit and a PNG,
/// JPEG, WebP, GIF or BMP (the extension stands in for `File.type`).
pub fn validate_image_file(file_name: &str, size: u64) -> Result<(), ImageProblem> {
    if size >= MAX_IMAGE_UPLOAD_BYTES {
        return Err(ImageProblem::TooLarge);
    }
    let extension = file_name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => Ok(()),
        _ => Err(ImageProblem::NotImage),
    }
}

// ------------------------------------------------------------ Files

fn text<'a>(record: &'a Value, key: &str) -> &'a str {
    record.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `file.id`.
pub fn file_id(file: &Value) -> &str {
    text(file, "id")
}

/// `extractFileId`: the first `file_...` in the text.
pub fn extract_file_id(s: &str) -> String {
    let Some(start) = s.find("file_") else {
        return String::new();
    };
    let tail = &s[start + 5..];
    let len = tail
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
        .count();
    if len == 0 {
        // `file_` alone is no match; look further on.
        return extract_file_id(&s[start + 5..]);
    }
    s[start..start + 5 + len].to_string()
}

/// `getLatestFileUrl`: the last version's file URL.
pub fn latest_file_url(file: &Value) -> String {
    file.get("versions")
        .and_then(Value::as_array)
        .and_then(|versions| versions.last())
        .and_then(|version| version.pointer("/file/url"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// `getUsefulDisplayName`: the display name or name, unless it only
/// repeats the id or is a `file_..._blob` name.
pub fn useful_display_name(file: &Value) -> String {
    let display = text(file, "displayName").trim();
    let name = text(file, "name").trim();
    let id = text(file, "id").trim();
    let visible = if display.is_empty() { name } else { display };
    if visible.is_empty() || visible == id || is_blob_name(visible) {
        return String::new();
    }
    visible.to_string()
}

/// `/^file_[\w-]+_blob$/i`.
fn is_blob_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some(body) = lower
        .strip_prefix("file_")
        .and_then(|rest| rest.strip_suffix("_blob"))
    else {
        return false;
    };
    !body.is_empty()
        && body
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// `alt`: `displayName || name || id`.
#[allow(dead_code)]
pub fn file_alt(file: &Value) -> String {
    for key in ["displayName", "name", "id"] {
        let value = text(file, key);
        if !value.is_empty() {
            return value.to_string();
        }
    }
    String::new()
}

/// `print.note || printId`.
#[allow(dead_code)]
pub fn print_label(print: &Value) -> String {
    let note = text(print, "note");
    if note.is_empty() {
        file_id(print).to_string()
    } else {
        note.to_string()
    }
}

/// `print.files.image`.
pub fn print_image(print: &Value) -> String {
    print
        .pointer("/files/image")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// `new Date(value).getTime()` of an ISO-like timestamp; 0 when it does
/// not parse (a missing timestamp is `new Date(0)`).
fn timestamp_ms(value: &str) -> i64 {
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(value) {
        return parsed.timestamp_millis();
    }
    for format in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f"] {
        if let Ok(parsed) = chrono::NaiveDateTime::parse_from_str(value, format) {
            return parsed.and_utc().timestamp_millis();
        }
    }
    0
}

/// `refreshPrints`' order: the newest `timestamp || createdAt` first.
pub fn sort_prints(rows: &mut [Value]) {
    let key = |print: &Value| {
        let stamp = match text(print, "timestamp") {
            "" => text(print, "createdAt"),
            stamp => stamp,
        };
        timestamp_ms(stamp)
    };
    rows.sort_by_key(|print| std::cmp::Reverse(key(print)));
}

/// `getFileList`'s rows as the file tabs show them: the list reversed.
pub fn file_rows(json: &Value) -> Vec<Value> {
    match json {
        Value::Array(rows) => rows.iter().rev().cloned().collect(),
        _ => Vec::new(),
    }
}

/// `deleteFile` and `uploadAsset`'s `args.json`: an object with a string
/// `id`.
pub fn uploaded_record(json: &Value) -> Option<Value> {
    json.get("id").and_then(Value::as_str).map(|_| json.clone())
}

/// Puts `uploaded` first and drops an older row with its id
/// (`confirmCroppedUpload`).
pub fn prepend_unique(rows: &mut Vec<Value>, uploaded: Value) {
    let id = file_id(&uploaded).to_string();
    rows.retain(|row| file_id(row) != id);
    rows.insert(0, uploaded);
}

// ------------------------------------------------------------ Profile media

/// `ProfileMediaField`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileField {
    Banner,
    UserIcon,
}

impl ProfileField {
    /// `PROFILE_MEDIA_URL_FIELD`.
    pub fn url_field(self) -> &'static str {
        match self {
            ProfileField::Banner => "bannerCustomUrl",
            ProfileField::UserIcon => "userIcon",
        }
    }

    /// The `mutatingKey` prefix (`fieldName`).
    pub fn key(self) -> &'static str {
        match self {
            ProfileField::Banner => "banner",
            ProfileField::UserIcon => "userIcon",
        }
    }
}

/// `normalizeVrchatEndpointDomain`: the endpoint without a trailing slash.
fn endpoint_domain(endpoint: &str) -> String {
    let trimmed = endpoint.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        "https://api.vrchat.cloud/api/1".to_string()
    } else {
        trimmed.to_string()
    }
}

/// `profileMediaFileUrl`: `<endpoint>/file/<id>/1`, empty for no file.
pub fn profile_media_file_url(endpoint: &str, file_id: &str) -> String {
    if file_id.is_empty() {
        String::new()
    } else {
        format!("{}/file/{file_id}/1", endpoint_domain(endpoint))
    }
}

/// `profileMediaUpdate`: the profile update that sets (or clears) a field.
pub fn profile_media_update(field: ProfileField, file_url: &str) -> Value {
    match field {
        ProfileField::UserIcon => json!({ "userIcon": file_url }),
        ProfileField::Banner if file_url.is_empty() => json!({ "bannerType": "avatarBanner" }),
        ProfileField::Banner => {
            json!({ "bannerType": "customImage", "bannerCustomUrl": file_url })
        }
    }
}

/// `isProfileMediaFileUsableWithoutVrcPlus`: only a camera icon.
pub fn usable_without_vrc_plus(field: ProfileField, file: &Value) -> bool {
    field == ProfileField::UserIcon
        && file
            .get("tags")
            .and_then(Value::as_array)
            .is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some("cameraIcon")))
}

/// `mergeCurrentUserMediaFields`: the media fields of a fresh profile over
/// the current user. `userIcon` and `bannerCustomUrl` always replace
/// (empty when missing); the others only when the profile has them.
pub fn merge_current_user_media_fields(user: &mut Value, profile: &Value) {
    let Some(user) = user.as_object_mut() else {
        return;
    };
    let get = |key: &str| profile.get(key).filter(|v| !v.is_null()).cloned();
    user.insert(
        "userIcon".into(),
        get("userIcon").unwrap_or_else(|| json!("")),
    );
    user.insert(
        "bannerCustomUrl".into(),
        get("bannerCustomUrl").unwrap_or_else(|| json!("")),
    );
    for key in [
        "iconUrl",
        "bannerUrl",
        "bannerType",
        "bannerColor",
        "iconType",
    ] {
        if let Some(value) = get(key) {
            user.insert(key.into(), value);
        }
    }
}

/// `isVrcPlusSupporter`: `$isVRCPlus` or the `system_supporter` tag.
pub fn is_vrc_plus(user: &Value) -> bool {
    user.get("$isVRCPlus")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || user
            .get("tags")
            .and_then(Value::as_array)
            .is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some("system_supporter")))
}

// ------------------------------------------------------------ Prints

/// `PrintFavoriteFilter`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrintFilter {
    #[default]
    All,
    Favorites,
    Others,
}

/// `PRINT_FAVORITE_FILTERS`.
pub const PRINT_FILTERS: [PrintFilter; 3] = [
    PrintFilter::All,
    PrintFilter::Favorites,
    PrintFilter::Others,
];

impl PrintFilter {
    pub fn index(self) -> usize {
        PRINT_FILTERS.iter().position(|f| *f == self).unwrap_or(0)
    }

    /// `view.tools.prints_filter.<filter>`.
    pub fn label_key(self) -> &'static str {
        match self {
            PrintFilter::All => "view.tools.prints_filter.all",
            PrintFilter::Favorites => "view.tools.prints_filter.favorites",
            PrintFilter::Others => "view.tools.prints_filter.others",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            PrintFilter::All => "all",
            PrintFilter::Favorites => "favorites",
            PrintFilter::Others => "others",
        }
    }
}

/// `visiblePrints`: the prints with an id, narrowed by the filter.
pub fn visible_prints(prints: &[Value], filter: PrintFilter, favorites: &[String]) -> Vec<Value> {
    let favorite = |print: &Value| favorites.iter().any(|id| id == file_id(print));
    prints
        .iter()
        .filter(|print| !file_id(print).trim().is_empty())
        .filter(|print| match filter {
            PrintFilter::All => true,
            PrintFilter::Favorites => favorite(print),
            PrintFilter::Others => !favorite(print),
        })
        .cloned()
        .collect()
}

/// `printFavoriteWarningMessageKey` / `printCleanupWarningMessageKey`.
pub fn favorite_warning_key(kind: Option<&str>) -> &'static str {
    match kind {
        Some("too_many_favorites") => "view.tools.prints_favorites.warning.too_many_favorites",
        _ => "",
    }
}

#[allow(dead_code)]
pub fn cleanup_warning_key(kind: Option<&str>) -> &'static str {
    match kind {
        Some("too_many_favorites") => {
            "view.tools.prints_favorites.warning.too_many_favorites_event"
        }
        _ => "",
    }
}

// ------------------------------------------------------------ Selection

/// `computeSelectionRangeKeys`: the inclusive range between two indexes,
/// clamped to the keys.
pub fn selection_range_keys(keys: &[String], from: isize, to: isize) -> Vec<String> {
    let start = from.min(to).max(0);
    let end = from.max(to).min(keys.len() as isize - 1);
    if start > end {
        return Vec::new();
    }
    keys[start as usize..=end as usize].to_vec()
}

/// `useTileSelectionState`: the selected keys of a grid, with shift
/// ranges. Kept in order of selection.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    selected: Vec<String>,
    last: Option<String>,
}

impl Selection {
    pub fn has_selection(&self) -> bool {
        !self.selected.is_empty()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.selected.iter().any(|k| k == key)
    }

    #[allow(dead_code)]
    pub fn selected(&self) -> &[String] {
        &self.selected
    }

    /// `isAllSelected`.
    pub fn is_all_selected(&self, keys: &[String]) -> bool {
        !keys.is_empty() && keys.iter().all(|k| self.contains(k))
    }

    /// `clearSelection`, and the reset of `resetToken`.
    pub fn clear(&mut self) {
        self.selected.clear();
        self.last = None;
    }

    /// The effect that drops selected keys that are no longer listed.
    pub fn retain_available(&mut self, keys: &[String]) {
        self.selected.retain(|k| keys.contains(k));
    }

    /// `toggleSelectAll`.
    pub fn toggle_select_all(&mut self, keys: &[String]) {
        if self.is_all_selected(keys) {
            self.clear();
            return;
        }
        self.selected = keys.to_vec();
        self.last = keys.last().cloned();
    }

    /// `selectItem`: with `shift`, the range from the last item touched.
    pub fn select_item(&mut self, keys: &[String], key: &str, checked: bool, shift: bool) {
        let Some(index) = keys.iter().position(|k| k == key) else {
            return;
        };
        let last_index = if shift {
            self.last
                .as_ref()
                .and_then(|last| keys.iter().position(|k| k == last))
        } else {
            None
        };
        let range = match last_index {
            Some(last) => selection_range_keys(keys, last as isize, index as isize),
            None => vec![key.to_string()],
        };
        for key in range {
            if checked {
                if !self.contains(&key) {
                    self.selected.push(key);
                }
            } else {
                self.selected.retain(|k| *k != key);
            }
        }
        self.last = Some(key.to_string());
    }
}

// ------------------------------------------------------------ Bulk delete

/// `GalleryBulkDeleteOutcome`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BulkOutcome {
    pub cancelled: bool,
    pub deleted: usize,
    pub failed: usize,
    pub last_error: String,
}

/// `runGalleryBulkDelete`: deletes the assets one by one, stopping when
/// cancelled or the sign-in changed; a failure is counted and the run goes
/// on. `on_deleted` runs only while the scope is valid; `on_progress` after
/// every asset with the count handled.
pub async fn run_bulk_delete<D, Fut>(
    asset_ids: &[String],
    mut delete_asset: D,
    mut is_cancelled: impl FnMut() -> bool,
    mut is_scope_valid: impl FnMut() -> bool,
    mut on_deleted: impl FnMut(&str),
    mut on_progress: impl FnMut(usize),
) -> BulkOutcome
where
    D: FnMut(String) -> Fut,
    Fut: Future<Output = Result<(), String>>,
{
    let mut deleted = 0;
    let mut failed = 0;
    let mut last_error = String::new();
    for asset_id in asset_ids {
        if is_cancelled() || !is_scope_valid() {
            break;
        }
        match delete_asset(asset_id.clone()).await {
            Ok(()) => {
                deleted += 1;
                if is_scope_valid() {
                    on_deleted(asset_id);
                }
            }
            Err(error) => {
                failed += 1;
                last_error = error;
            }
        }
        on_progress(deleted + failed);
    }
    BulkOutcome {
        cancelled: is_cancelled(),
        deleted,
        failed,
        last_error,
    }
}

/// `unwrapVrchatResponse`: the body of a VRChat response, or the API's own
/// message (else `fallback`).
pub fn response_json(status: i32, data: &str, fallback: &str) -> Result<Value, String> {
    let json = serde_json::from_str::<Value>(data).ok();
    let api_error = json
        .as_ref()
        .and_then(|j| j.get("error"))
        .filter(|e| e.is_object() || e.as_str().is_some_and(|s| !s.trim().is_empty()));
    if (200..300).contains(&status) && api_error.is_none() {
        return Ok(json.unwrap_or(Value::Null));
    }
    let message = api_error
        .and_then(|e| {
            e.as_str()
                .map(str::to_string)
                .or_else(|| e.get("message").and_then(Value::as_str).map(str::to_string))
        })
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| fallback.to_string());
    Err(message)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    #[test]
    fn route_tab_is_sanitized() {
        assert_eq!(Tab::sanitize("prints"), Tab::Prints);
        assert_eq!(Tab::sanitize("icons"), Tab::Icons);
        assert_eq!(Tab::sanitize("bogus"), Tab::Gallery);
        assert_eq!(Tab::sanitize(""), Tab::Gallery);
    }

    /// Polls a future that never waits to its end.
    fn block_on<T>(future: impl Future<Output = T>) -> T {
        let mut future = pin!(future);
        let mut cx = Context::from_waker(Waker::noop());
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("the future waited"),
        }
    }

    fn ids(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn tabs_sanitize_to_the_first_one() {
        assert_eq!(Tab::sanitize("icons"), Tab::Icons);
        assert_eq!(Tab::sanitize("prints"), Tab::Prints);
        assert_eq!(Tab::sanitize("gallery"), Tab::Gallery);
        assert_eq!(Tab::sanitize("inventory"), Tab::Gallery);
        assert_eq!(Tab::sanitize(""), Tab::Gallery);
        assert_eq!(tab_count(3), "3/64");
    }

    #[test]
    fn only_the_gallery_and_icons_upload_without_vrc_plus() {
        assert!(UploadTarget::Gallery.allowed(false));
        assert!(UploadTarget::Icons.allowed(false));
        assert!(!UploadTarget::Prints.allowed(false));
        assert!(!UploadTarget::Emojis.allowed(false));
        assert!(!UploadTarget::Stickers.allowed(false));
        assert!(UploadTarget::Stickers.allowed(true));
        assert_eq!(UploadTarget::Emojis.aspect(), 1.);
        assert_eq!(UploadTarget::Prints.aspect(), 16. / 9.);
    }

    #[test]
    fn density_falls_back_to_standard_and_scales_the_tiles() {
        assert_eq!(Density::sanitize(" dense "), Density::Dense);
        assert_eq!(Density::sanitize("compact"), Density::Compact);
        assert_eq!(Density::sanitize("huge"), Density::Standard);
        assert_eq!(Density::Standard.config().file_tile_min_width, 200.);
        assert_eq!(Density::Compact.config().prints_tile_min_width, 210.);
        assert_eq!(Density::Dense.config().tile_grid_gap, 8.);
        assert_eq!(Density::Standard.inventory_columns(500.), 2);
        assert_eq!(Density::Standard.inventory_columns(800.), 3);
        assert_eq!(Density::Compact.inventory_columns(1300.), 5);
        assert_eq!(Density::Dense.inventory_columns(1600.), 7);
    }

    #[test]
    fn print_notes_are_cut_to_32_characters() {
        let (note, timestamp) = build_print_upload_params(
            Some("123456789012345678901234567890123"),
            "2026-06-09T10:11:12",
        );
        assert_eq!(note, "12345678901234567890123456789012");
        assert_eq!(timestamp, "2026-06-09T10:11:12");
        assert_eq!(build_print_upload_params(None, "t").0, "");
        assert_eq!(local_timestamp().len(), 19);
    }

    #[test]
    fn image_files_are_checked_by_size_and_extension() {
        assert!(validate_image_file("a.PNG", 10).is_ok());
        assert!(validate_image_file("a.jpeg", 10).is_ok());
        assert_eq!(
            validate_image_file("a.png", MAX_IMAGE_UPLOAD_BYTES),
            Err(ImageProblem::TooLarge)
        );
        assert_eq!(
            validate_image_file("a.svg", 10),
            Err(ImageProblem::NotImage)
        );
        assert_eq!(validate_image_file("png", 10), Err(ImageProblem::NotImage));
    }

    #[test]
    fn file_ids_are_found_in_urls() {
        assert_eq!(
            extract_file_id("https://api.vrchat.cloud/api/1/file/file_ab12-cd/3/file"),
            "file_ab12-cd"
        );
        assert_eq!(extract_file_id("no file here"), "");
        assert_eq!(extract_file_id("file_ then file_x1"), "file_x1");
        assert_eq!(extract_file_id(""), "");
    }

    #[test]
    fn the_latest_version_gives_the_url_and_names_hide_ids() {
        let file = json!({
            "id": "file_1",
            "versions": [
                {"file": {"url": "old"}},
                {"file": {"url": "new"}}
            ]
        });
        assert_eq!(latest_file_url(&file), "new");
        assert_eq!(latest_file_url(&json!({})), "");
        assert_eq!(
            useful_display_name(&json!({"displayName": "Cat", "id": "file_1"})),
            "Cat"
        );
        assert_eq!(
            useful_display_name(&json!({"name": "file_1", "id": "file_1"})),
            ""
        );
        assert_eq!(
            useful_display_name(&json!({"name": "File_ab-1_Blob", "id": "file_1"})),
            ""
        );
        assert_eq!(file_alt(&json!({"name": "n", "id": "i"})), "n");
        assert_eq!(file_alt(&json!({"id": "i"})), "i");
    }

    #[test]
    fn prints_sort_newest_first_and_filter_by_favorite() {
        let mut rows = vec![
            json!({"id": "a", "timestamp": "2026-01-01T00:00:00.000Z"}),
            json!({"id": "b", "createdAt": "2026-03-01T00:00:00.000Z"}),
            json!({"id": "c", "timestamp": "2026-02-01T00:00:00.000Z"}),
            json!({"id": "d"}),
        ];
        sort_prints(&mut rows);
        let order: Vec<&str> = rows.iter().map(file_id).collect();
        assert_eq!(order, vec!["b", "c", "a", "d"]);

        let rows = vec![json!({"id": "a"}), json!({"id": " "}), json!({"id": "b"})];
        let favorites = ids(&["b"]);
        let pick = |filter| -> Vec<String> {
            visible_prints(&rows, filter, &favorites)
                .iter()
                .map(|p| file_id(p).to_string())
                .collect()
        };
        assert_eq!(pick(PrintFilter::All), ids(&["a", "b"]));
        assert_eq!(pick(PrintFilter::Favorites), ids(&["b"]));
        assert_eq!(pick(PrintFilter::Others), ids(&["a"]));
    }

    #[test]
    fn profile_media_urls_and_updates() {
        assert_eq!(
            profile_media_file_url("https://api.vrchat.cloud/api/1/", "file_1"),
            "https://api.vrchat.cloud/api/1/file/file_1/1"
        );
        assert_eq!(profile_media_file_url("x", ""), "");
        assert_eq!(
            profile_media_update(ProfileField::UserIcon, "u"),
            json!({"userIcon": "u"})
        );
        assert_eq!(
            profile_media_update(ProfileField::Banner, "u"),
            json!({"bannerType": "customImage", "bannerCustomUrl": "u"})
        );
        assert_eq!(
            profile_media_update(ProfileField::Banner, ""),
            json!({"bannerType": "avatarBanner"})
        );
        let camera = json!({"tags": ["cameraIcon"]});
        assert!(usable_without_vrc_plus(ProfileField::UserIcon, &camera));
        assert!(!usable_without_vrc_plus(ProfileField::Banner, &camera));
        assert!(!usable_without_vrc_plus(
            ProfileField::UserIcon,
            &json!({"tags": []})
        ));
    }

    #[test]
    fn media_fields_merge_over_the_current_user() {
        let mut user = json!({"id": "usr_1", "iconUrl": "old", "bannerUrl": "keep"});
        merge_current_user_media_fields(
            &mut user,
            &json!({"userIcon": "u", "iconUrl": "new", "bannerType": "color"}),
        );
        assert_eq!(user["userIcon"], "u");
        assert_eq!(user["bannerCustomUrl"], "");
        assert_eq!(user["iconUrl"], "new");
        assert_eq!(user["bannerUrl"], "keep");
        assert_eq!(user["bannerType"], "color");
    }

    #[test]
    fn vrc_plus_is_the_flag_or_the_tag() {
        assert!(is_vrc_plus(&json!({"$isVRCPlus": true})));
        assert!(is_vrc_plus(&json!({"tags": ["system_supporter"]})));
        assert!(!is_vrc_plus(&json!({"tags": ["admin"]})));
        assert!(!is_vrc_plus(&json!({})));
    }

    #[test]
    fn warning_keys_only_know_too_many_favorites() {
        assert_eq!(
            favorite_warning_key(Some("too_many_favorites")),
            "view.tools.prints_favorites.warning.too_many_favorites"
        );
        assert_eq!(favorite_warning_key(Some("x")), "");
        assert_eq!(favorite_warning_key(None), "");
        assert_eq!(
            cleanup_warning_key(Some("too_many_favorites")),
            "view.tools.prints_favorites.warning.too_many_favorites_event"
        );
        assert_eq!(cleanup_warning_key(None), "");
    }

    #[test]
    fn selection_ranges_are_inclusive_and_clamped() {
        let keys = ids(&["a", "b", "c", "d", "e"]);
        assert_eq!(selection_range_keys(&keys, 1, 3), ids(&["b", "c", "d"]));
        assert_eq!(selection_range_keys(&keys, 3, 1), ids(&["b", "c", "d"]));
        assert_eq!(selection_range_keys(&keys, 2, 2), ids(&["c"]));
        assert_eq!(selection_range_keys(&keys, -5, 2), ids(&["a", "b", "c"]));
        assert_eq!(selection_range_keys(&keys, 2, 999), ids(&["c", "d", "e"]));
        assert!(selection_range_keys(&[], 0, 3).is_empty());
    }

    #[test]
    fn shift_select_extends_to_a_range() {
        let keys = ids(&["a", "b", "c", "d", "e"]);
        let mut selection = Selection::default();
        selection.select_item(&keys, "b", true, false);
        selection.select_item(&keys, "d", true, true);
        assert_eq!(selection.selected(), ids(&["b", "c", "d"]).as_slice());
        assert!(selection.has_selection());
        assert!(!selection.is_all_selected(&keys));
        // Unchecking with shift removes the range from the last key (d) to b.
        selection.select_item(&keys, "b", false, true);
        assert!(selection.selected().is_empty());
    }

    #[test]
    fn select_all_toggles_and_unknown_keys_are_ignored() {
        let keys = ids(&["a", "b"]);
        let mut selection = Selection::default();
        selection.toggle_select_all(&keys);
        assert!(selection.is_all_selected(&keys));
        selection.toggle_select_all(&keys);
        assert!(!selection.has_selection());
        selection.select_item(&keys, "zzz", true, false);
        assert!(!selection.has_selection());
        selection.toggle_select_all(&keys);
        selection.retain_available(&ids(&["b"]));
        assert_eq!(selection.selected(), ids(&["b"]).as_slice());
        assert!(!Selection::default().is_all_selected(&[]));
    }

    struct Run {
        deleted: RefCell<Vec<String>>,
        progress: RefCell<Vec<usize>>,
    }

    fn run(
        asset_ids: &[&str],
        fail: &'static [&'static str],
        cancel_after: Option<&'static str>,
        scope_off_after: Option<&'static str>,
    ) -> (BulkOutcome, Run, Vec<String>) {
        let ran = Run {
            deleted: RefCell::default(),
            progress: RefCell::default(),
        };
        let called = RefCell::new(Vec::new());
        let cancelled = Cell::new(false);
        let scope = Cell::new(true);
        let outcome = block_on(run_bulk_delete(
            &ids(asset_ids),
            |id| {
                called.borrow_mut().push(id.clone());
                if cancel_after == Some(id.as_str()) {
                    cancelled.set(true);
                }
                if scope_off_after == Some(id.as_str()) {
                    scope.set(false);
                }
                let failed = fail.contains(&id.as_str());
                async move {
                    if failed {
                        Err("HTTP 500".to_string())
                    } else {
                        Ok(())
                    }
                }
            },
            || cancelled.get(),
            || scope.get(),
            |id| ran.deleted.borrow_mut().push(id.to_string()),
            |done| ran.progress.borrow_mut().push(done),
        ));
        (outcome, ran, called.into_inner())
    }

    #[test]
    fn bulk_delete_removes_every_asset_in_order_and_reports_progress() {
        let (outcome, ran, _) = run(&["a", "b", "c"], &[], None, None);
        assert_eq!(
            outcome,
            BulkOutcome {
                cancelled: false,
                deleted: 3,
                failed: 0,
                last_error: String::new()
            }
        );
        assert_eq!(*ran.deleted.borrow(), ids(&["a", "b", "c"]));
        assert_eq!(*ran.progress.borrow(), vec![1, 2, 3]);
    }

    #[test]
    fn bulk_delete_goes_on_after_a_failure() {
        let (outcome, ran, _) = run(&["a", "b", "c"], &["b"], None, None);
        assert_eq!(outcome.deleted, 2);
        assert_eq!(outcome.failed, 1);
        assert_eq!(outcome.last_error, "HTTP 500");
        assert_eq!(*ran.deleted.borrow(), ids(&["a", "c"]));
    }

    #[test]
    fn bulk_delete_stops_at_the_next_asset_once_cancelled() {
        let (outcome, ran, _) = run(&["a", "b", "c"], &[], Some("a"), None);
        assert!(outcome.cancelled);
        assert_eq!(outcome.deleted, 1);
        assert_eq!(*ran.deleted.borrow(), ids(&["a"]));
    }

    #[test]
    fn bulk_delete_stops_without_removing_once_the_sign_in_changes() {
        let (outcome, ran, called) = run(&["a", "b", "c"], &[], None, Some("a"));
        assert_eq!(called, ids(&["a"]));
        assert_eq!(outcome.deleted, 1);
        assert!(!outcome.cancelled);
        assert!(ran.deleted.borrow().is_empty());
    }

    #[test]
    fn responses_unwrap_the_body_or_the_api_message() {
        assert_eq!(
            response_json(200, r#"[{"id":"file_1"}]"#, "x").unwrap(),
            json!([{"id": "file_1"}])
        );
        assert_eq!(
            response_json(404, r#"{"error":{"message":"Not found"}}"#, "fallback"),
            Err("Not found".to_string())
        );
        assert_eq!(
            response_json(500, "", "fallback"),
            Err("fallback".to_string())
        );
        assert_eq!(
            response_json(200, r#"{"error":"nope"}"#, "fallback"),
            Err("nope".to_string())
        );
    }
}
