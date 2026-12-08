//! The Performance tab's logic, without any UI: `shared/constants/
//! avatarPerformance.ts`, `shared/utils/avatarPerformance.ts`
//! (`assessPerformanceStat`), `avatarPerformancePresentation.ts` (the stat
//! groups and `formatStatValue`) and `lib/fileAnalysis.ts` (which packages
//! are analysed and how a reply becomes a `FileAnalysisRecord`).

use serde_json::{json, Map, Value};
use vrcx_0_native_kit::dates::{format_number, NumberStyle};

pub const EMPTY: &str = "\u{2014}";

/// `PERFORMANCE_RANKS`.
const RANKS: [&str; 5] = ["Excellent", "Good", "Medium", "Poor", "VeryPoor"];

const TEXTURE_BYTES_PER_MIB: f64 = 1_048_576.0;

// ------------------------------------------------------------ Platforms

/// `PerformancePlatform`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Pc,
    Android,
    Ios,
}

/// `PLATFORM_TABS`, in order.
pub const PLATFORMS: [Platform; 3] = [Platform::Pc, Platform::Android, Platform::Ios];

impl Platform {
    /// The `PlatformInfo` key.
    pub fn key(self) -> &'static str {
        match self {
            Platform::Pc => "pc",
            Platform::Android => "android",
            Platform::Ios => "ios",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Platform::Pc => "PC",
            Platform::Android => "Android",
            Platform::Ios => "iOS",
        }
    }
    /// The key of the analysis (VRChat's platform name).
    pub fn analysis_key(self) -> &'static str {
        match self {
            Platform::Pc => "standalonewindows",
            Platform::Android => "android",
            Platform::Ios => "ios",
        }
    }
    /// `performanceDocsUrl`.
    pub fn docs_url(self) -> String {
        let section = if self == Platform::Pc { "pc" } else { "mobile" };
        format!(
            "https://creators.vrchat.com/avatars/avatar-performance-ranking-system/#{section}-limits"
        )
    }
}

// ------------------------------------------------------------ Limits

type Limits = [f64; 4];

/// `PC_PERFORMANCE_LIMITS`: the Excellent, Good, Medium and Poor maximums.
fn pc_limits(key: &str) -> Option<Limits> {
    Some(match key {
        "totalPolygons" => [32000., 70000., 70000., 70000.],
        "totalTextureUsage" => [40., 75., 110., 150.],
        "skinnedMeshCount" => [1., 2., 8., 16.],
        "meshCount" => [4., 8., 16., 24.],
        "materialSlotsUsed" => [4., 8., 16., 32.],
        "physBoneComponentCount" => [4., 8., 16., 32.],
        "physBoneTransformCount" => [16., 64., 128., 256.],
        "physBoneColliderCount" => [4., 8., 16., 32.],
        "physBoneCollisionCheckCount" => [32., 128., 256., 512.],
        "contactCount" => [8., 16., 24., 32.],
        "constraintCount" => [100., 250., 300., 350.],
        "constraintDepth" => [20., 50., 80., 100.],
        "animatorCount" => [1., 4., 16., 32.],
        "boneCount" => [75., 150., 256., 400.],
        "lightCount" => [0., 0., 0., 1.],
        "particleSystemCount" => [0., 4., 8., 16.],
        "totalMaxParticles" => [0., 300., 1000., 2500.],
        "meshParticleMaxPolygons" => [0., 1000., 2000., 5000.],
        "particleTrailsEnabled" => [0., 0., 1., 1.],
        "particleCollisionEnabled" => [0., 0., 1., 1.],
        "trailRendererCount" => [1., 2., 4., 8.],
        "lineRendererCount" => [1., 2., 4., 8.],
        "raycastCount" => [1., 4., 8., 15.],
        "clothCount" => [0., 1., 1., 1.],
        "totalClothVertices" => [0., 50., 100., 200.],
        "physicsColliders" => [0., 1., 8., 8.],
        "physicsRigidbodies" => [0., 1., 8., 8.],
        "audioSourceCount" => [1., 4., 8., 8.],
        _ => return None,
    })
}

/// `MOBILE_PERFORMANCE_LIMITS`.
fn mobile_limits(key: &str) -> Option<Limits> {
    Some(match key {
        "totalPolygons" => [7500., 10000., 15000., 20000.],
        "totalTextureUsage" => [10., 18., 25., 40.],
        "skinnedMeshCount" => [1., 1., 2., 2.],
        "meshCount" => [1., 1., 2., 2.],
        "materialSlotsUsed" => [1., 1., 2., 4.],
        "animatorCount" => [1., 1., 1., 2.],
        "boneCount" => [75., 90., 150., 150.],
        "physBoneComponentCount" => [0., 4., 6., 8.],
        "physBoneTransformCount" => [0., 16., 32., 64.],
        "physBoneColliderCount" => [0., 4., 8., 16.],
        "physBoneCollisionCheckCount" => [0., 16., 32., 64.],
        "contactCount" => [2., 4., 8., 16.],
        "constraintCount" => [30., 60., 120., 150.],
        "constraintDepth" => [5., 15., 35., 50.],
        "particleSystemCount" => [0., 0., 0., 2.],
        "totalMaxParticles" => [0., 0., 0., 200.],
        "meshParticleMaxPolygons" => [0., 0., 0., 400.],
        "particleTrailsEnabled" => [0., 0., 0., 1.],
        "particleCollisionEnabled" => [0., 0., 0., 1.],
        "trailRendererCount" => [0., 0., 0., 1.],
        "lineRendererCount" => [0., 0., 0., 1.],
        "raycastCount" => [1., 2., 4., 8.],
        _ => return None,
    })
}

/// `MOBILE_REMOVED_STATS`.
fn mobile_removed(key: &str) -> bool {
    matches!(
        key,
        "lightCount"
            | "clothCount"
            | "totalClothVertices"
            | "physicsColliders"
            | "physicsRigidbodies"
            | "audioSourceCount"
    )
}

/// `PERFORMANCE_BOUNDS_LIMITS`.
const BOUNDS_LIMITS: [[f64; 3]; 4] = [[2.5, 2.5, 2.5], [4., 4., 4.], [5., 6., 5.], [5., 6., 5.]];

// ------------------------------------------------------------ Assessment

/// `StatAssessment.maximum`.
#[derive(Clone, Debug, PartialEq)]
pub enum Max {
    Number(f64),
    Bool(bool),
    Bounds([f64; 3]),
}

impl Max {
    fn to_value(&self) -> Value {
        match self {
            Max::Number(n) => json!(n),
            Max::Bool(b) => json!(b),
            Max::Bounds(b) => json!(b),
        }
    }
}

/// `StatAssessment`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assessment {
    pub maximum: Option<Max>,
    pub rank: Option<&'static str>,
    pub ratio: Option<f64>,
    pub removed: bool,
}

fn assess_bounds(value: Option<&Value>) -> Assessment {
    let Some(axes) = value.and_then(Value::as_array).filter(|a| a.len() == 3) else {
        return Assessment::default();
    };
    let mut bounds = [0.; 3];
    for (slot, axis) in bounds.iter_mut().zip(axes) {
        match axis.as_f64() {
            Some(n) if n.is_finite() && n >= 0. => *slot = n,
            _ => return Assessment::default(),
        }
    }
    let index = BOUNDS_LIMITS
        .iter()
        .position(|limit| bounds.iter().zip(limit).all(|(axis, max)| axis <= max));
    let maximum = BOUNDS_LIMITS[3];
    Assessment {
        maximum: Some(Max::Bounds(maximum)),
        rank: Some(RANKS[index.unwrap_or(4)]),
        ratio: Some(
            bounds
                .iter()
                .zip(maximum)
                .map(|(axis, max)| axis / max)
                .fold(f64::MIN, f64::max),
        ),
        removed: false,
    }
}

fn assess_scalar(value: f64, limits: Limits) -> Assessment {
    let index = limits.iter().position(|limit| value <= *limit);
    let maximum = limits[3];
    Assessment {
        maximum: Some(Max::Number(maximum)),
        rank: Some(RANKS[index.unwrap_or(4)]),
        ratio: Some(if maximum > 0. {
            value / maximum
        } else if value > 0. {
            1.
        } else {
            0.
        }),
        removed: false,
    }
}

/// `assessPerformanceStat`. Missing or invalid values and undocumented
/// metrics must not look like zero/Excellent.
pub fn assess_stat(key: &str, value: Option<&Value>, platform: Platform) -> Assessment {
    if platform != Platform::Pc && mobile_removed(key) {
        return Assessment {
            removed: true,
            ..Assessment::default()
        };
    }
    if key == "bounds" {
        return assess_bounds(value);
    }
    let limits = if platform == Platform::Pc {
        pc_limits(key)
    } else {
        mobile_limits(key)
    };
    let Some(limits) = limits else {
        return Assessment::default();
    };
    if key == "particleTrailsEnabled" || key == "particleCollisionEnabled" {
        let Some(flag) = value.and_then(Value::as_bool) else {
            return Assessment::default();
        };
        let assessment = assess_scalar(f64::from(u8::from(flag)), limits);
        let maximum = matches!(assessment.maximum, Some(Max::Number(n)) if n != 0.);
        return Assessment {
            maximum: Some(Max::Bool(maximum)),
            ..assessment
        };
    }
    let Some(number) = value
        .filter(|v| v.is_number())
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite() && *n >= 0.)
    else {
        return Assessment::default();
    };
    let numeric = if key == "totalTextureUsage" {
        number / TEXTURE_BYTES_PER_MIB
    } else {
        number
    };
    assess_scalar(numeric, limits)
}

// ------------------------------------------------------------ Presentation

/// `PerformanceStat.format`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Number,
    Boolean,
    Bounds,
}

/// `PerformanceStat`.
pub struct Stat {
    pub key: &'static str,
    /// The `dialog.avatar.performance.stat.<label>` key.
    pub label: &'static str,
    pub format: Format,
    pub unit: Option<&'static str>,
}

const fn stat(key: &'static str, label: &'static str) -> Stat {
    Stat {
        key,
        label,
        format: Format::Number,
        unit: None,
    }
}

const fn flag(key: &'static str, label: &'static str) -> Stat {
    Stat {
        key,
        label,
        format: Format::Boolean,
        unit: None,
    }
}

/// `TRIANGLE_STAT`.
pub const TRIANGLE_STAT: Stat = stat("totalPolygons", "triangles");

/// `PerformanceStatGroup`: the `dialog.avatar.performance.group.<label>` key.
pub struct StatGroup {
    pub label: &'static str,
    pub stats: &'static [Stat],
}

/// `PERFORMANCE_STAT_GROUPS`.
pub const STAT_GROUPS: [StatGroup; 3] = [
    StatGroup {
        label: "geometry",
        stats: &[
            Stat {
                key: "bounds",
                label: "bounds",
                format: Format::Bounds,
                unit: Some("m"),
            },
            stat("skinnedMeshCount", "skinned_meshes"),
            stat("meshCount", "basic_meshes"),
            stat("materialSlotsUsed", "material_slots"),
            stat("boneCount", "bones"),
            stat("totalVertices", "vertices"),
            stat("blendShapeCount", "blend_shapes"),
        ],
    },
    StatGroup {
        label: "dynamics",
        stats: &[
            stat("physBoneComponentCount", "physbone_components"),
            stat("physBoneTransformCount", "affected_transforms"),
            stat("physBoneColliderCount", "physbone_colliders"),
            stat("physBoneCollisionCheckCount", "collision_checks"),
            stat("contactCount", "contacts"),
            stat("constraintCount", "constraints"),
            stat("constraintDepth", "constraint_depth"),
        ],
    },
    StatGroup {
        label: "components",
        stats: &[
            stat("animatorCount", "animators"),
            stat("particleSystemCount", "particle_systems"),
            stat("totalMaxParticles", "max_particles"),
            stat("meshParticleMaxPolygons", "mesh_particle_triangles"),
            stat("lightCount", "lights"),
            stat("audioSourceCount", "audio_sources"),
            stat("raycastCount", "raycasts"),
            stat("clothCount", "cloths"),
            stat("totalClothVertices", "cloth_vertices"),
            stat("trailRendererCount", "trail_renderers"),
            stat("lineRendererCount", "line_renderers"),
            stat("physicsColliders", "physics_colliders"),
            stat("physicsRigidbodies", "rigidbodies"),
            flag("particleTrailsEnabled", "particle_trails"),
            flag("particleCollisionEnabled", "particle_collision"),
        ],
    },
];

/// `formatBounds`: `a×b×c`, two fraction digits at most.
fn format_bounds(value: Option<&Value>, locale: &str) -> String {
    let numbers: Vec<String> = value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .map(|n| format_number(n, locale, NumberStyle::MaxFraction(2)))
        .collect();
    if numbers.is_empty() {
        EMPTY.into()
    } else {
        numbers.join("\u{00d7}")
    }
}

/// `formatStatValue`; `yes` and `no` are the translated booleans.
pub fn format_stat_value(
    value: Option<&Value>,
    format: Format,
    locale: &str,
    yes: &str,
    no: &str,
) -> String {
    if format == Format::Boolean {
        if let Some(flag) = value.and_then(Value::as_bool) {
            return if flag { yes } else { no }.into();
        }
    }
    if format == Format::Bounds {
        return format_bounds(value, locale);
    }
    match value.filter(|v| v.is_number()).and_then(Value::as_f64) {
        Some(n) => format_number(n, locale, NumberStyle::Default),
        None => EMPTY.into(),
    }
}

/// The limit shown after a value (`PerformanceMetric`'s `limit`): none for
/// flags and for unranked stats.
pub fn format_limit(
    maximum: Option<&Max>,
    format: Format,
    locale: &str,
    yes: &str,
    no: &str,
) -> Option<String> {
    let maximum = maximum?;
    (format != Format::Boolean)
        .then(|| format_stat_value(Some(&maximum.to_value()), format, locale, yes, no))
}

/// `PerformanceFact`'s value text: `measured/limit unit`.
pub fn fact_text(value: &str, limit: Option<&str>, unit: Option<&str>) -> String {
    let measured = if value.is_empty() { EMPTY } else { value };
    let suffix = match unit {
        Some(unit) if measured != EMPTY => format!(" {unit}"),
        _ => String::new(),
    };
    match limit {
        Some(limit) if !limit.is_empty() => format!("{measured}/{limit}{suffix}"),
        _ => format!("{measured}{suffix}"),
    }
}

/// The rank spelled out next to a Poor or Very Poor value.
pub fn shows_rank_detail(rank: Option<&str>) -> bool {
    matches!(rank, Some("Poor" | "VeryPoor"))
}

/// Does a record carry anything worth a tab (`hasAvatarPerformanceDetails`)?
pub fn has_details(records: &Map<String, Value>) -> bool {
    let present = |v: Option<&Value>| match v {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    };
    records.values().any(|analysis| {
        [
            "fileSize",
            "uncompressedSize",
            "_fileSize",
            "_uncompressedSize",
            "_totalTextureUsage",
        ]
        .iter()
        .any(|k| present(analysis.get(k)))
            || analysis
                .get("avatarStats")
                .and_then(Value::as_object)
                .is_some_and(|stats| stats.values().any(|v| present(Some(v))))
    })
}

// ------------------------------------------------------------ File analysis

/// `FileAnalysisRequest` for one platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub platform: String,
    pub file_id: String,
    pub version: i64,
    pub variant: String,
}

/// `extractFileId`: the first `file_[0-9A-Za-z-]+`.
fn extract_file_id(text: &str) -> &str {
    let mut from = 0;
    while let Some(found) = text[from..].find("file_") {
        let start = from + found;
        let rest = &text[start + 5..];
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(rest.len());
        if len > 0 {
            return &text[start..start + 5 + len];
        }
        from = start + 5;
    }
    ""
}

/// `extractFileVersion`: the digits after `/file_<id>/`.
fn extract_file_version(text: &str) -> &str {
    let mut from = 0;
    while let Some(found) = text[from..].find("/file_") {
        let after = from + found + 6;
        let rest = &text[after..];
        let id_len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(rest.len());
        if id_len > 0 && rest[id_len..].starts_with('/') {
            let digits = &rest[id_len + 1..];
            let n = digits
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(digits.len());
            if n > 0 {
                return &digits[..n];
            }
        }
        from = after;
    }
    ""
}

/// `parseInt(text, 10)`: the leading digits.
fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let n = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..n].parse::<i64>().ok().map(|v| v * sign)
}

/// `compareUnityVersion`: is the package's `unitySortNumber` no newer than
/// the SDK's Unity version.
pub fn compare_unity_version(unity_sort_number: &str, sdk_unity_version: &str) -> bool {
    let parts: Vec<&str> = sdk_unity_version.split('.').collect();
    if sdk_unity_version.is_empty() || parts.len() < 3 {
        return false;
    }
    let pad = |s: &str| format!("{s:0>2}");
    let mut current = format!("{}{}", parts[0], pad(parts[1]));
    match parts[2].find(|c: char| c.is_ascii_alphabetic()) {
        Some(index) => {
            current.push_str(&pad(&parts[2][..index]));
            current.push('0');
            current.push(if parts[2][index..].starts_with('p') {
                '1'
            } else {
                '0'
            });
            current.push('0');
        }
        None => current.push_str("000"),
    }
    current.retain(|c| c.is_ascii_digit());
    match (parse_int(unity_sort_number), parse_int(&current)) {
        (Some(sort), Some(sdk)) => sort <= sdk,
        _ => false,
    }
}

fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// `isAnalyzablePackage`.
fn is_analyzable(package: &Value, sdk_unity_version: &str) -> bool {
    if !package.is_object() {
        return false;
    }
    let variant = text_of(package.get("variant"));
    if !variant.is_empty() && variant != "standard" && variant != "security" {
        return false;
    }
    let sort = match package.get("unitySortNumber") {
        Some(Value::Number(n)) if n.as_f64() == Some(0.) => String::new(),
        other => text_of(other),
    };
    !(!sdk_unity_version.is_empty()
        && !sort.is_empty()
        && !compare_unity_version(&sort, sdk_unity_version))
}

/// `collectFileAnalysisRequests`: the newest analysable package of each
/// platform.
pub fn collect_requests(unity_packages: Option<&Value>, sdk_unity_version: &str) -> Vec<Request> {
    let mut requests: Vec<Request> = Vec::new();
    let packages = unity_packages
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for package in packages.iter().rev() {
        if !is_analyzable(package, sdk_unity_version) {
            continue;
        }
        let platform = text_of(package.get("platform")).trim().to_string();
        if platform.is_empty() || requests.iter().any(|r| r.platform == platform) {
            continue;
        }
        let asset_url = text_of(package.get("assetUrl"));
        let file_id = extract_file_id(&asset_url);
        let version = parse_int(extract_file_version(&asset_url));
        let variant = match text_of(package.get("variant")).as_str() {
            "" | "standard" => "security".to_string(),
            other => other.to_string(),
        };
        let (false, Some(version)) = (file_id.is_empty(), version) else {
            continue;
        };
        requests.push(Request {
            platform,
            file_id: file_id.to_string(),
            version,
            variant,
        });
    }
    requests
}

/// `Number(value)` then `${(size / 1048576).toFixed(2)} MB`; empty when not
/// a number.
fn format_mib(value: Option<&Value>) -> String {
    let size = match value {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) if s.trim().is_empty() => Some(0.),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        Some(Value::Null) => Some(0.),
        Some(Value::Bool(b)) => Some(f64::from(u8::from(*b))),
        _ => None,
    };
    match size.filter(|n| n.is_finite()) {
        Some(n) => format!("{:.2} MB", n / TEXTURE_BYTES_PER_MIB),
        None => String::new(),
    }
}

/// `formatFileAnalysis`: the whole reply, plus the display sizes.
pub fn format_file_analysis(json: &Value) -> Option<Value> {
    let reply = json.as_object()?;
    let success = match reply.get("success") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64() != Some(0.),
        Some(_) => true,
    };
    if !success {
        return None;
    }
    let mut record = reply.clone();
    record.insert(
        "_fileSize".into(),
        json!(if reply.contains_key("fileSize") {
            format_mib(reply.get("fileSize"))
        } else {
            String::new()
        }),
    );
    if reply.contains_key("uncompressedSize") {
        record.insert(
            "_uncompressedSize".into(),
            json!(format_mib(reply.get("uncompressedSize"))),
        );
    }
    if let Some(usage) = reply
        .get("avatarStats")
        .and_then(|s| s.get("totalTextureUsage"))
    {
        record.insert("_totalTextureUsage".into(), json!(format_mib(Some(usage))));
    }
    if let Some(rating) = reply.get("performanceRating").filter(|r| r.is_string()) {
        record.insert("performanceRating".into(), rating.clone());
    }
    Some(Value::Object(record))
}

/// What one analysis reply came to.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Record(Value),
    /// HTTP 202: VRChat has not finished analysing the file.
    Pending,
    Failed,
}

/// `unwrapVrchatResponse` + `isPendingFileAnalysisError` +
/// `formatFileAnalysis`.
pub fn analysis_outcome(status: i32, data: &str) -> Outcome {
    let failed = !(200..300).contains(&status);
    let Ok(json) = serde_json::from_str::<Value>(data) else {
        return Outcome::Failed;
    };
    let error = json.get("error");
    let api_error = match error {
        Some(Value::Object(_)) => true,
        Some(Value::String(s)) => !s.trim().is_empty(),
        _ => false,
    };
    if failed || api_error {
        let effective = if api_error {
            let code = error
                .and_then(|e| e.get("status_code"))
                .or_else(|| json.get("status_code"))
                .and_then(Value::as_i64)
                .filter(|c| (100..=599).contains(c))
                .map(|c| c as i32);
            code.unwrap_or(if failed { status } else { 0 })
        } else {
            status
        };
        return if effective == 202 {
            Outcome::Pending
        } else {
            Outcome::Failed
        };
    }
    format_file_analysis(&json).map_or(Outcome::Failed, Outcome::Record)
}

/// `selectPackageUnityVersion`.
pub fn package_unity_version(config: &Value) -> String {
    ["maximumUnityVersionForUploads", "sdkUnityVersion"]
        .into_iter()
        .map(|k| text_of(config.get(k)))
        .find(|v| !v.is_empty())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assess(key: &str, value: Value, platform: Platform) -> Assessment {
        assess_stat(key, Some(&value), platform)
    }

    // avatarPerformance.test.ts

    #[test]
    fn matches_the_in_game_pc_examples() {
        let cases: [(&str, Value, Max, &str); 9] = [
            (
                "totalPolygons",
                json!(272878),
                Max::Number(70000.),
                "VeryPoor",
            ),
            (
                "meshParticleMaxPolygons",
                json!(1584),
                Max::Number(5000.),
                "Medium",
            ),
            ("physicsColliders", json!(2), Max::Number(8.), "Medium"),
            ("physicsRigidbodies", json!(1), Max::Number(8.), "Good"),
            ("lightCount", json!(1), Max::Number(1.), "Poor"),
            (
                "particleTrailsEnabled",
                json!(true),
                Max::Bool(true),
                "Medium",
            ),
            (
                "particleCollisionEnabled",
                json!(false),
                Max::Bool(true),
                "Excellent",
            ),
            (
                "bounds",
                json!([2, 2.19, 2]),
                Max::Bounds([5., 6., 5.]),
                "Excellent",
            ),
            (
                "totalTextureUsage",
                json!(58.99 * 1048576.),
                Max::Number(150.),
                "Good",
            ),
        ];
        for (key, value, maximum, rank) in cases {
            let got = assess(key, value, Platform::Pc);
            assert_eq!(got.maximum, Some(maximum), "{key}");
            assert_eq!(got.rank, Some(rank), "{key}");
        }
    }

    #[test]
    fn reports_how_far_a_stat_sits_along_its_poor_budget() {
        let ratio = |key, value, platform| assess(key, value, platform).ratio;
        assert_eq!(
            ratio("totalPolygons", json!(35000), Platform::Pc),
            Some(0.5)
        );
        assert_eq!(
            ratio("totalPolygons", json!(140000), Platform::Pc),
            Some(2.)
        );
        assert_eq!(ratio("bounds", json!([1, 6, 1]), Platform::Pc), Some(1.));
        assert_eq!(
            ratio("particleCollisionEnabled", json!(false), Platform::Pc),
            Some(0.)
        );
        assert_eq!(ratio("totalVertices", json!(500), Platform::Pc), None);
    }

    #[test]
    fn keeps_exact_boundaries_in_the_better_rank_and_checks_every_bounds_axis() {
        let rank = |key, value| assess(key, value, Platform::Pc).rank;
        assert_eq!(rank("totalPolygons", json!(70000)), Some("Good"));
        assert_eq!(rank("totalPolygons", json!(70001)), Some("VeryPoor"));
        assert_eq!(rank("bounds", json!([5, 6, 5])), Some("Medium"));
        assert_eq!(rank("bounds", json!([5, 6.01, 5])), Some("VeryPoor"));
    }

    #[test]
    fn uses_mobile_thresholds_on_android_and_ios() {
        for platform in [Platform::Android, Platform::Ios] {
            let polygons = assess("totalPolygons", json!(15000), platform);
            assert_eq!(polygons.maximum, Some(Max::Number(20000.)));
            assert_eq!(polygons.rank, Some("Medium"));
            assert_eq!(
                assess("physBoneComponentCount", json!(9), platform).rank,
                Some("VeryPoor")
            );
            assert_eq!(
                assess("particleTrailsEnabled", json!(true), platform).rank,
                Some("Poor")
            );
            assert_eq!(
                assess("lightCount", json!(0), platform),
                Assessment {
                    removed: true,
                    ..Assessment::default()
                }
            );
        }
    }

    #[test]
    fn does_not_fabricate_ratings_for_missing_malformed_or_unranked_stats() {
        for value in [json!(null), json!(-1), json!("12"), json!(false)] {
            assert_eq!(
                assess("totalPolygons", value, Platform::Pc),
                Assessment::default()
            );
        }
        assert_eq!(
            assess_stat("totalPolygons", None, Platform::Pc),
            Assessment::default()
        );
        assert_eq!(
            assess("totalVertices", json!(500), Platform::Pc),
            Assessment::default()
        );
        assert_eq!(
            assess("bounds", json!([1, 2]), Platform::Pc),
            Assessment::default()
        );
        assert_eq!(
            assess("particleTrailsEnabled", json!(1), Platform::Pc),
            Assessment::default()
        );
    }

    // AvatarDialogPerformanceTab.test.tsx

    #[test]
    fn switches_thresholds_and_documentation_with_the_platform() {
        let pc = assess("totalPolygons", json!(18000), Platform::Pc);
        let limit = format_limit(pc.maximum.as_ref(), Format::Number, "en", "Yes", "No");
        assert_eq!(fact_text("18,000", limit.as_deref(), None), "18,000/70,000");
        let android = assess("totalPolygons", json!(18000), Platform::Android);
        let limit = format_limit(android.maximum.as_ref(), Format::Number, "en", "Yes", "No");
        assert_eq!(fact_text("18,000", limit.as_deref(), None), "18,000/20,000");
        assert_eq!(android.rank, Some("Poor"));
        assert!(Platform::Pc.docs_url().ends_with("#pc-limits"));
        for platform in [Platform::Android, Platform::Ios] {
            assert_eq!(
                platform.docs_url(),
                "https://creators.vrchat.com/avatars/avatar-performance-ranking-system/#mobile-limits"
            );
        }
    }

    #[test]
    fn formats_the_detailed_stats() {
        let text = |key: &str, value: Value, platform| {
            let stat = std::iter::once(&TRIANGLE_STAT)
                .chain(STAT_GROUPS.iter().flat_map(|g| g.stats.iter()))
                .find(|s| s.key == key)
                .unwrap();
            let assessment = assess_stat(key, Some(&value), platform);
            let limit = format_limit(assessment.maximum.as_ref(), stat.format, "en", "Yes", "No");
            let measured = format_stat_value(Some(&value), stat.format, "en", "Yes", "No");
            fact_text(&measured, limit.as_deref(), stat.unit)
        };
        assert_eq!(
            text("totalPolygons", json!(123456), Platform::Pc),
            "123,456/70,000"
        );
        assert_eq!(text("totalVertices", json!(65432), Platform::Pc), "65,432");
        assert_eq!(text("raycastCount", json!(4), Platform::Pc), "4/15");
        assert_eq!(
            text("particleTrailsEnabled", json!(true), Platform::Pc),
            "Yes"
        );
        assert_eq!(
            text("particleCollisionEnabled", json!(false), Platform::Pc),
            "No"
        );
        assert_eq!(
            text("bounds", json!([1.5, 2.456, 1]), Platform::Pc),
            "1.5\u{00d7}2.46\u{00d7}1/5\u{00d7}6\u{00d7}5 m"
        );
        assert_eq!(text("bounds", json!([]), Platform::Pc), "\u{2014}");
    }

    #[test]
    fn spells_out_poor_ranks_only() {
        assert!(shows_rank_detail(Some("Poor")));
        assert!(shows_rank_detail(Some("VeryPoor")));
        assert!(!shows_rank_detail(Some("Medium")));
        assert!(!shows_rank_detail(None));
    }

    #[test]
    fn shows_an_empty_value_without_its_unit() {
        assert_eq!(fact_text("", None, Some("MB")), EMPTY);
        assert_eq!(fact_text("32.00", Some("150"), Some("MB")), "32.00/150 MB");
    }

    #[test]
    fn mobile_hides_the_removed_stats() {
        for platform in [Platform::Android, Platform::Ios] {
            assert!(assess("lightCount", json!(0), platform).removed);
        }
        assert!(!assess("lightCount", json!(0), Platform::Pc).removed);
    }

    #[test]
    fn the_tab_needs_some_detail() {
        let mut records = Map::new();
        assert!(!has_details(&records));
        records.insert("android".into(), json!({ "performanceRating": "Good" }));
        assert!(!has_details(&records));
        records.insert("ios".into(), json!({ "_fileSize": "3.00 MB" }));
        assert!(has_details(&records));
        let mut stats = Map::new();
        stats.insert(
            "ios".into(),
            json!({ "avatarStats": { "totalPolygons": 1 } }),
        );
        assert!(has_details(&stats));
    }

    // lib/fileAnalysis.ts

    #[test]
    fn reads_the_file_id_and_version_from_an_asset_url() {
        let url = "https://api.vrchat.cloud/api/1/file/file_ab12-CD/7/file";
        assert_eq!(extract_file_id(url), "file_ab12-CD");
        assert_eq!(extract_file_version(url), "7");
        assert_eq!(extract_file_id("https://example.com"), "");
        assert_eq!(extract_file_version("https://example.com/file_x/"), "");
    }

    #[test]
    fn compares_unity_versions() {
        assert!(compare_unity_version("20220322000", "2022.3.22f1"));
        assert!(!compare_unity_version("20220401000", "2022.3.22f1"));
        assert!(!compare_unity_version("1", "2022"));
        assert!(!compare_unity_version("1", ""));
    }

    #[test]
    fn requests_the_newest_analysable_package_per_platform() {
        let packages = json!([
            { "platform": "standalonewindows", "variant": "standard",
              "assetUrl": "https://x/file/file_old/1/file" },
            { "platform": "standalonewindows", "variant": "standard",
              "assetUrl": "https://x/file/file_new/4/file" },
            { "platform": "android", "variant": "impostor",
              "assetUrl": "https://x/file/file_imp/2/file" },
            { "platform": "android", "variant": "security",
              "assetUrl": "https://x/file/file_and/3/file" },
            { "platform": "ios", "assetUrl": "https://x/nothing" },
            "junk"
        ]);
        let requests = collect_requests(Some(&packages), "");
        assert_eq!(
            requests,
            vec![
                Request {
                    platform: "android".into(),
                    file_id: "file_and".into(),
                    version: 3,
                    variant: "security".into(),
                },
                Request {
                    platform: "standalonewindows".into(),
                    file_id: "file_new".into(),
                    version: 4,
                    variant: "security".into(),
                },
            ]
        );
        assert!(collect_requests(None, "").is_empty());
    }

    #[test]
    fn skips_packages_newer_than_the_sdk() {
        let packages = json!([
            { "platform": "android", "unitySortNumber": "20220401000",
              "assetUrl": "https://x/file/file_a/1/file" },
        ]);
        assert!(collect_requests(Some(&packages), "2022.3.22f1").is_empty());
        assert_eq!(collect_requests(Some(&packages), "").len(), 1);
    }

    #[test]
    fn formats_a_reply_and_keeps_all_of_it() {
        let reply = json!({
            "success": true,
            "fileSize": 12.5 * 1048576.,
            "uncompressedSize": 48.25 * 1048576.,
            "performanceRating": "Good",
            "avatarStats": { "totalTextureUsage": 32 * 1048576 },
            "extra": 1,
        });
        let record = format_file_analysis(&reply).unwrap();
        assert_eq!(record["_fileSize"], "12.50 MB");
        assert_eq!(record["_uncompressedSize"], "48.25 MB");
        assert_eq!(record["_totalTextureUsage"], "32.00 MB");
        assert_eq!(record["performanceRating"], "Good");
        assert_eq!(record["extra"], 1);
        assert!(format_file_analysis(&json!({ "success": false })).is_none());
        assert!(format_file_analysis(&json!("x")).is_none());
        assert_eq!(
            format_file_analysis(&json!({ "success": true })).unwrap()["_fileSize"],
            ""
        );
    }

    #[test]
    fn tells_a_pending_analysis_from_a_failed_one() {
        assert_eq!(
            analysis_outcome(202, r#"{"error":{"message":"wait","status_code":202}}"#),
            Outcome::Pending
        );
        assert_eq!(analysis_outcome(202, "{}"), Outcome::Failed);
        assert_eq!(
            analysis_outcome(404, r#"{"error":{"message":"gone","status_code":404}}"#),
            Outcome::Failed
        );
        assert_eq!(analysis_outcome(500, "not json"), Outcome::Failed);
        assert!(matches!(
            analysis_outcome(200, r#"{"success":true,"fileSize":1048576}"#),
            Outcome::Record(_)
        ));
        assert_eq!(
            analysis_outcome(200, r#"{"success":false}"#),
            Outcome::Failed
        );
    }

    #[test]
    fn prefers_the_upload_unity_version() {
        let config = json!({ "maximumUnityVersionForUploads": "6000.0.1f1", "sdkUnityVersion": "2022.3.22f1" });
        assert_eq!(package_unity_version(&config), "6000.0.1f1");
        assert_eq!(
            package_unity_version(&json!({ "sdkUnityVersion": "2022.3.22f1" })),
            "2022.3.22f1"
        );
        assert_eq!(package_unity_version(&json!({})), "");
    }
}
