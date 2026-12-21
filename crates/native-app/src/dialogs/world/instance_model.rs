//! The pure logic behind the new instance form (`worldInstances.ts`,
//! `worldInstanceCreateOptions.ts`, `worldInstanceDisplayNamePresets.ts`,
//! the normalizers of `worldDialogHelpers.ts`,
//! `resolveNewInstanceAfterCreateAction` of `useWorldInstanceActions.ts`
//! and the spoken language options of `userLanguage.ts`).

use serde_json::Value;
use vrcx_0_application::social::UserGroupsOverviewOutput;
use vrcx_0_contracts::vrchat_requests::{
    InstanceCreateGroupAccessType, InstanceCreateMinimumAvatarPerformance, InstanceCreateRegion,
    InstanceCreateType,
};
use vrcx_0_core::location::parse_location;
use vrcx_0_core::vrchat_endpoints::VRCHAT_SITE_ORIGIN;

pub(super) const DISPLAY_NAME_MAX: usize = 128;
pub(super) const DESCRIPTION_MAX: usize = 256;
pub(super) const VIBE_LIMIT: usize = 3;
pub(super) const LANGUAGE_LIMIT: usize = 3;
const DISPLAY_NAME_PRESET_LIMIT: usize = 10;
/// `PROFILE_LIST_LIMIT`.
const PROFILE_LIST_LIMIT: usize = 3;

pub(super) const DISPLAY_NAME_KEY: &str = "instanceDialogDisplayName";
pub(super) const DISPLAY_NAME_PRESETS_KEY: &str = "instanceDialogDisplayNamePresets";

/// `WorldNewInstanceForm`, without the fields that live in text inputs.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Form {
    pub legacy: bool,
    pub access_type: String,
    pub region: String,
    pub group_id: String,
    pub group_name: String,
    pub group_access_type: String,
    pub minimum_avatar_performance: String,
    pub queue_enabled: bool,
    pub age_gate: bool,
    pub display_name: String,
    pub display_name_presets: Vec<String>,
    pub description: String,
    pub category_id: String,
    pub vibe_ids: Vec<String>,
    pub languages: Vec<String>,
    pub role_ids: String,
    pub instance_name: String,
    pub legacy_user_id: String,
    pub strict: bool,
}

impl Default for Form {
    /// `normalTabDefaults` on the Normal tab.
    fn default() -> Self {
        Self {
            legacy: false,
            access_type: "public".into(),
            region: "US West".into(),
            group_id: String::new(),
            group_name: String::new(),
            group_access_type: "plus".into(),
            minimum_avatar_performance: String::new(),
            queue_enabled: true,
            age_gate: false,
            display_name: String::new(),
            display_name_presets: Vec::new(),
            description: String::new(),
            category_id: String::new(),
            vibe_ids: Vec::new(),
            languages: Vec::new(),
            role_ids: String::new(),
            instance_name: String::new(),
            legacy_user_id: String::new(),
            strict: false,
        }
    }
}

/// `NewInstanceAfterCreateAction`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AfterCreate {
    None,
    SelfInvite,
    OpenInGame,
}

/// `resolveNewInstanceAfterCreateAction`.
pub(super) fn resolve_after_create(requested: bool, game_running: bool) -> AfterCreate {
    match (requested, game_running) {
        (false, _) => AfterCreate::None,
        (true, true) => AfterCreate::OpenInGame,
        (true, false) => AfterCreate::SelfInvite,
    }
}

fn text(v: Option<&Value>, key: &str) -> String {
    crate::entity::json::s(v, key).to_string()
}

fn first(values: impl IntoIterator<Item = String>) -> String {
    values
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or_default()
}

/// `parseRoleIds`.
pub(super) fn parse_role_ids(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .collect()
}

/// `resolveInstanceLocation`.
pub(super) fn resolve_instance_location(world_id: &str, instance: &Value) -> String {
    let i = Some(instance);
    let location = text(i, "location");
    if !location.is_empty() {
        return location;
    }
    let raw_id = text(i, "id");
    if raw_id.contains(':') {
        return raw_id;
    }
    let instance_id = first([text(i, "instanceId"), raw_id]);
    let world_id = world_id.trim();
    if !world_id.is_empty() && !instance_id.is_empty() {
        format!("{world_id}:{instance_id}")
    } else {
        String::new()
    }
}

/// `encodeURIComponent`.
fn encode_component(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `getLaunchURL` (`vrchatLaunchUrl`).
pub(super) fn launch_url(world_id: &str, instance_id: &str, short_name: &str) -> String {
    let mut url = format!(
        "{VRCHAT_SITE_ORIGIN}/home/launch?worldId={}",
        encode_component(world_id)
    );
    if !instance_id.is_empty() {
        url.push_str(&format!("&instanceId={}", encode_component(instance_id)));
    }
    if !short_name.is_empty() {
        url.push_str(&format!("&shortName={}", encode_component(short_name)));
    }
    url
}

/// `regionTagMap`.
fn region_tag(region: &str) -> Option<&'static str> {
    match region {
        "US West" => Some("us"),
        "US East" => Some("use"),
        "Europe" => Some("eu"),
        "Japan" => Some("jp"),
        _ => None,
    }
}

/// `buildLegacyInstanceTag`.
#[allow(clippy::too_many_arguments)]
pub(super) fn legacy_instance_tag(
    instance_name: &str,
    user_id: &str,
    access_type: &str,
    group_id: &str,
    group_access_type: &str,
    region: &str,
    age_gate: bool,
    strict: bool,
) -> String {
    let mut tags = String::new();
    if !instance_name.is_empty() {
        tags.push_str(instance_name);
    }
    if access_type != "public" {
        match access_type {
            "friends+" => tags.push_str(&format!("~hidden({user_id})")),
            "friends" => tags.push_str(&format!("~friends({user_id})")),
            "group" => {
                tags.push_str(&format!("~group({group_id})"));
                tags.push_str(&format!("~groupAccessType({group_access_type})"));
            }
            _ => tags.push_str(&format!("~private({user_id})")),
        }
        if access_type == "invite+" {
            tags.push_str("~canRequestInvite");
        }
    }
    if access_type == "group" && age_gate {
        tags.push_str("~ageGate");
    }
    if let Some(code) = region_tag(region) {
        tags.push_str(&format!("~region({code})"));
    }
    if strict && (access_type == "invite" || access_type == "friends") {
        tags.push_str("~strict");
    }
    tags
}

/// `CreatedWorldInstance`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Created {
    pub location: String,
    pub short_name: String,
    pub secure_or_short_name: String,
    pub url: String,
    pub access_type: String,
    pub owner_id: String,
    pub group_id: String,
}

impl Created {
    /// `created.shortName || created.secureOrShortName || ''`.
    pub fn token(&self) -> String {
        first([self.short_name.clone(), self.secure_or_short_name.clone()])
    }
}

/// `buildLegacyCreatedInstance`.
pub(super) fn build_legacy_created(
    world_id: &str,
    form: &Form,
    current_user_id: &str,
    legacy_seed: &str,
) -> Created {
    let legacy_user_id = first([
        form.legacy_user_id.trim().to_string(),
        current_user_id.trim().to_string(),
    ]);
    let sanitized: String = form
        .instance_name
        .trim()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let instance_name = if sanitized.is_empty() {
        legacy_seed.to_string()
    } else {
        sanitized
    };
    let access_type = or_default(&form.access_type, "public");
    let instance_id = legacy_instance_tag(
        &instance_name,
        &legacy_user_id,
        &access_type,
        &form.group_id,
        if form.group_access_type.is_empty() {
            "plus"
        } else {
            &form.group_access_type
        },
        if form.region.is_empty() {
            "US West"
        } else {
            &form.region
        },
        form.age_gate,
        form.strict && (access_type == "invite" || access_type == "friends"),
    );
    let location = format!("{world_id}:{instance_id}");
    let parsed = parse_location(&location);
    let group_id = parsed.group_id.clone().unwrap_or_default();
    Created {
        location: if parsed.tag.is_empty() {
            location
        } else {
            parsed.tag.clone()
        },
        short_name: String::new(),
        secure_or_short_name: String::new(),
        url: launch_url(&parsed.world_id, &parsed.instance_id, &parsed.short_name),
        access_type,
        owner_id: first([group_id.clone(), legacy_user_id]),
        group_id,
    }
}

/// `CreatedInstanceFallback`.
#[derive(Clone, Debug, Default)]
pub(super) struct Fallback {
    pub access_type: String,
    pub owner_id: String,
    pub group_id: String,
}

/// `buildCreatedInstanceDetails`.
pub(super) fn build_created_details(
    location: &str,
    instance: &Value,
    fallback: &Fallback,
) -> Created {
    let parsed = parse_location(location);
    let src = Some(instance);
    let owner = instance.get("owner");
    let group = instance.get("group");
    let short_name = first([text(src, "shortName"), parsed.short_name.trim().to_string()]);
    let secure_or_short_name = first([short_name.clone(), text(src, "secureName")]);
    let launch_location = first([parsed.tag.clone(), location.trim().to_string()]);
    let group_id = first([
        text(src, "groupId"),
        text(src, "group_id"),
        text(group, "id"),
        text(group, "groupId"),
        fallback.group_id.trim().to_string(),
        parsed.group_id.clone().unwrap_or_default(),
    ]);
    Created {
        url: launch_url(&parsed.world_id, &parsed.instance_id, &short_name),
        location: launch_location,
        short_name,
        secure_or_short_name,
        access_type: first([
            text(src, "accessType"),
            fallback.access_type.trim().to_string(),
            parsed.access_type.clone(),
        ]),
        owner_id: first([
            text(src, "ownerId"),
            text(owner, "id"),
            text(src, "creatorId"),
            fallback.owner_id.trim().to_string(),
            parsed.user_id.clone().unwrap_or_default(),
        ]),
        group_id,
    }
}

// ------------------------------------------------------------ Normalizers

/// `normalizeInstanceRegion`.
pub(super) fn normalize_region(value: &str) -> &'static str {
    match value.trim() {
        "us" | "US West" => "US West",
        "use" | "US East" => "US East",
        "eu" | "Europe" => "Europe",
        "jp" | "Japan" => "Japan",
        _ => "",
    }
}

/// `normalizeInstanceAccessType`.
pub(super) fn normalize_access_type(value: &str) -> &'static str {
    match value.trim() {
        "public" => "public",
        "friends" => "friends",
        "friends+" => "friends+",
        "invite" => "invite",
        "invite+" => "invite+",
        "group" => "group",
        _ => "",
    }
}

/// `normalizeGroupAccessType`.
pub(super) fn normalize_group_access_type(value: &str) -> &'static str {
    match value.trim() {
        "members" => "members",
        "plus" => "plus",
        "public" => "public",
        _ => "",
    }
}

/// `normalizeMinimumAvatarPerformance`.
pub(super) fn normalize_minimum_avatar_performance(value: &str) -> &'static str {
    match value.trim() {
        "Poor" => "Poor",
        "Medium" => "Medium",
        "Good" => "Good",
        _ => "",
    }
}

/// `WorldNewInstanceDefaults`.
#[derive(Clone, Debug, Default)]
pub(super) struct Seed {
    pub access_type: String,
    pub region: String,
    pub group_id: String,
    pub group_name: String,
    pub group_access_type: String,
}

/// `normalizeNewInstanceSeed`: the fields a seed sets, empty when unset.
pub(super) fn normalize_seed(seed: Option<&Seed>) -> Seed {
    let Some(seed) = seed else {
        return Seed::default();
    };
    let group_id = seed.group_id.trim().to_string();
    let access_type = if group_id.is_empty() {
        normalize_access_type(&seed.access_type).to_string()
    } else {
        "group".to_string()
    };
    Seed {
        access_type,
        region: normalize_region(&seed.region).to_string(),
        group_id,
        group_name: seed.group_name.trim().to_string(),
        group_access_type: normalize_group_access_type(&seed.group_access_type).to_string(),
    }
}

/// `InstanceGroupOption`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct GroupOption {
    pub id: String,
    pub name: String,
    pub privacy: Option<String>,
    /// `None` when unknown (the permission request failed).
    pub permissions: Option<Vec<String>>,
}

/// `groupLabel`.
pub(super) fn group_label(group: &GroupOption) -> String {
    first([group.name.trim().to_string(), group.id.clone()])
}

/// `instanceGroupOptions`: the overview's groups (already by name), without
/// permissions when they could not be read, so nothing is filtered.
pub(super) fn instance_group_options(overview: UserGroupsOverviewOutput) -> Vec<GroupOption> {
    let degraded = overview.permissions_degraded;
    overview
        .groups
        .into_iter()
        .map(|g| GroupOption {
            id: g.group_id,
            name: g.name,
            privacy: g.privacy,
            permissions: (!degraded).then_some(g.permissions),
        })
        .collect()
}

/// `canCreateGroupInstance`; `None` is an unknown group.
pub(super) fn can_create_group_instance(group: Option<&GroupOption>, access_type: &str) -> bool {
    let Some(group) = group else {
        return true;
    };
    if access_type == "public" && group.privacy.as_deref() == Some("private") {
        return false;
    }
    let Some(permissions) = group.permissions.as_ref() else {
        return true;
    };
    // `GROUP_INSTANCE_CREATE_PERMISSIONS`.
    let needed = match access_type {
        "members" => "group-instance-open-create",
        "plus" => "group-instance-plus-create",
        "public" => "group-instance-public-create",
        _ => "",
    };
    permissions.iter().any(|p| p == "*" || p == needed)
}

/// `isInstanceCreatableGroup`.
pub(super) fn is_instance_creatable_group(group: &GroupOption) -> bool {
    ["members", "plus", "public"]
        .iter()
        .any(|access| can_create_group_instance(Some(group), access))
}

/// `detailsSummary`: the set values of the collapsed details on one line,
/// empty when nothing is set.
pub(super) fn details_summary(
    category: Option<String>,
    languages: Vec<String>,
    vibes: Vec<String>,
    description: &str,
) -> String {
    // The web's span collapses the description's line breaks.
    let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
    category
        .into_iter()
        .chain(languages)
        .chain(vibes)
        .chain(std::iter::once(description))
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

// ------------------------------------------------------------ Display names

/// `normalizeInstanceDialogDisplayName`.
pub(super) fn normalize_display_name(value: &str) -> String {
    value.trim().to_string()
}

/// `normalizeInstanceDialogDisplayNamePresets`.
pub(super) fn normalize_display_name_presets(values: &[String], fallback: &str) -> Vec<String> {
    let mut next: Vec<String> = Vec::new();
    for value in std::iter::once(fallback).chain(values.iter().map(String::as_str)) {
        let value = normalize_display_name(value);
        if !value.is_empty() && !next.contains(&value) {
            next.push(value);
        }
    }
    next.truncate(DISPLAY_NAME_PRESET_LIMIT);
    next
}

/// `prependInstanceDialogDisplayNamePreset`.
pub(super) fn prepend_display_name_preset(values: &[String], value: &str) -> Vec<String> {
    normalize_display_name_presets(values, &normalize_display_name(value))
}

// ------------------------------------------------------------ Create options

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OptionKind {
    Category,
    Vibe,
}

impl OptionKind {
    fn key(self) -> &'static str {
        match self {
            Self::Category => "category",
            Self::Vibe => "vibe",
        }
    }
}

/// `optionTranslationSlug`.
fn option_slug(name: &str) -> String {
    let lower = name.to_lowercase().replace('+', " plus");
    let mut out = String::new();
    let mut gap = false;
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap && !out.is_empty() {
                out.push('_');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    out
}

/// The i18n key `instanceCreateOptionTranslation` looks up, if any.
pub(super) fn option_translation_key(name: &str, kind: OptionKind) -> Option<String> {
    let slug = option_slug(name);
    (!slug.is_empty()).then(|| format!("dialog.new_instance.{}_options.{slug}", kind.key()))
}

/// `instanceCreateOptionTranslation`: `translate` gives the key's text, or
/// an empty string when the key has none.
pub(super) fn option_translation(
    name: &str,
    kind: OptionKind,
    translate: impl Fn(&str) -> String,
) -> String {
    let translated = option_translation_key(name, kind)
        .map(|key| translate(&key))
        .unwrap_or_default();
    if translated != name {
        translated
    } else {
        String::new()
    }
}

/// `instanceCreateOptionLabel`.
pub(super) fn option_label(
    name: &str,
    kind: OptionKind,
    translate: impl Fn(&str) -> String,
) -> String {
    let translated = option_translation(name, kind, translate);
    if translated.is_empty() {
        name.to_string()
    } else {
        format!("{name} ({translated})")
    }
}

/// `pickInstanceCreateOptionIds`.
pub(super) fn pick_option_ids(ids: &[String], options: &[(String, String)]) -> Vec<String> {
    ids.iter()
        .filter(|id| options.iter().any(|(offered, _)| offered == *id))
        .cloned()
        .collect()
}

// ------------------------------------------------------------ API mapping

/// `toApiAccessType`.
pub(super) fn api_type(access_type: &str) -> InstanceCreateType {
    match access_type {
        "friends" => InstanceCreateType::Friends,
        "friends+" => InstanceCreateType::Hidden,
        "invite" | "invite+" => InstanceCreateType::Private,
        "group" => InstanceCreateType::Group,
        _ => InstanceCreateType::Public,
    }
}

/// `toRegionCode`.
pub(super) fn api_region(region: &str) -> InstanceCreateRegion {
    match region {
        "US East" => InstanceCreateRegion::Use,
        "Europe" => InstanceCreateRegion::Eu,
        "Japan" => InstanceCreateRegion::Jp,
        _ => InstanceCreateRegion::Us,
    }
}

pub(super) fn api_group_access_type(value: &str) -> InstanceCreateGroupAccessType {
    match value {
        "members" => InstanceCreateGroupAccessType::Members,
        "public" => InstanceCreateGroupAccessType::Public,
        _ => InstanceCreateGroupAccessType::Plus,
    }
}

pub(super) fn api_minimum_avatar_performance(
    value: &str,
) -> Option<InstanceCreateMinimumAvatarPerformance> {
    match value {
        "Poor" => Some(InstanceCreateMinimumAvatarPerformance::Poor),
        "Medium" => Some(InstanceCreateMinimumAvatarPerformance::Medium),
        "Good" => Some(InstanceCreateMinimumAvatarPerformance::Good),
        _ => None,
    }
}

// ------------------------------------------------------------ Defaults

/// What `loadNewInstanceDefaults` reads from the config.
#[derive(Clone, Debug, Default)]
pub(super) struct Stored {
    pub access_type: String,
    pub region: String,
    pub group_id: String,
    pub group_access_type: String,
    pub minimum_avatar_performance: String,
    pub age_gate: bool,
    pub queue_enabled: bool,
    pub display_name: String,
    pub display_name_presets: Vec<String>,
    pub description: String,
    pub category_id: String,
    pub vibe_ids: Vec<String>,
    pub languages: Vec<String>,
    pub instance_name: String,
    pub legacy_user_id: String,
}

/// `loadNewInstanceDefaults`: the form a new dialog opens with.
pub(super) fn build_defaults(
    stored: &Stored,
    seed: Option<&Seed>,
    groups: &[GroupOption],
    options: Option<&super::CreateOptions>,
    current_user_id: &str,
) -> Form {
    let seed = normalize_seed(seed);
    let selected_group_id = first([seed.group_id.clone(), stored.group_id.trim().to_string()]);
    let selected_group = groups.iter().find(|g| g.id == selected_group_id);
    let remembered_category: Vec<String> = if stored.category_id.is_empty() {
        Vec::new()
    } else {
        vec![stored.category_id.clone()]
    };
    let (category_id, vibe_ids) = match options {
        Some(o) => (
            pick_option_ids(&remembered_category, &o.categories)
                .into_iter()
                .next()
                .or_else(|| o.categories.first().map(|(id, _)| id.clone()))
                .unwrap_or_default(),
            pick_option_ids(&stored.vibe_ids, &o.vibes),
        ),
        None => (
            remembered_category.into_iter().next().unwrap_or_default(),
            stored.vibe_ids.clone(),
        ),
    };
    Form {
        access_type: first([
            seed.access_type.clone(),
            normalize_access_type(&stored.access_type).to_string(),
            if selected_group_id.is_empty() {
                "public".into()
            } else {
                "group".into()
            },
        ]),
        region: first([
            seed.region.clone(),
            normalize_region(&stored.region).to_string(),
            "US West".into(),
        ]),
        group_name: first([
            selected_group.map(|g| g.name.clone()).unwrap_or_default(),
            seed.group_name.clone(),
        ]),
        group_id: selected_group_id,
        group_access_type: first([
            seed.group_access_type,
            normalize_group_access_type(&stored.group_access_type).to_string(),
            "plus".into(),
        ]),
        minimum_avatar_performance: normalize_minimum_avatar_performance(
            &stored.minimum_avatar_performance,
        )
        .to_string(),
        queue_enabled: stored.queue_enabled,
        age_gate: stored.age_gate,
        display_name: stored.display_name.clone(),
        display_name_presets: normalize_display_name_presets(
            &stored.display_name_presets,
            &stored.display_name,
        ),
        description: stored.description.clone(),
        category_id,
        vibe_ids,
        languages: normalize_language_keys(&stored.languages),
        role_ids: String::new(),
        instance_name: stored.instance_name.clone(),
        legacy_user_id: first([stored.legacy_user_id.clone(), current_user_id.to_string()]),
        legacy: false,
        strict: false,
    }
}

/// `instanceDiscoveryDetailEntries`.
fn discovery_entries(form: &Form) -> Vec<(&'static str, String)> {
    vec![
        ("instanceDialogDescription", form.description.clone()),
        ("instanceDialogCategoryId", form.category_id.clone()),
        (
            "instanceDialogVibeIds",
            serde_json::to_string(&form.vibe_ids).unwrap_or_else(|_| "[]".into()),
        ),
        (
            "instanceDialogLanguages",
            serde_json::to_string(&form.languages).unwrap_or_else(|_| "[]".into()),
        ),
    ]
}

fn or_default(value: &str, fallback: &str) -> String {
    if value.is_empty() {
        fallback.to_string()
    } else {
        value.to_string()
    }
}

fn flag(value: bool) -> String {
    if value { "true" } else { "false" }.to_string()
}

/// The entries both `saveNewInstanceDraft` and `createWorldInstance` write.
fn common_entries(form: &Form) -> Vec<(&'static str, String)> {
    let mut entries = vec![
        (
            "instanceDialogAccessType",
            or_default(&form.access_type, "public"),
        ),
        ("instanceRegion", or_default(&form.region, "US West")),
        ("instanceDialogGroupId", form.group_id.clone()),
        (
            "instanceDialogGroupAccessType",
            or_default(&form.group_access_type, "plus"),
        ),
        (
            "instanceDialogMinimumAvatarPerformance",
            form.minimum_avatar_performance.clone(),
        ),
        ("instanceDialogQueueEnabled", flag(form.queue_enabled)),
        ("instanceDialogAgeGate", flag(form.age_gate)),
        (DISPLAY_NAME_KEY, form.display_name.clone()),
    ];
    entries.extend(discovery_entries(form));
    entries
}

/// `saveNewInstanceDraft`.
pub(super) fn draft_entries(form: &Form, current_user_id: &str) -> Vec<(&'static str, String)> {
    let mut entries = common_entries(form);
    entries.push(("instanceDialogInstanceName", form.instance_name.clone()));
    entries.push((
        "instanceDialogUserId",
        if form.legacy_user_id == current_user_id {
            String::new()
        } else {
            form.legacy_user_id.clone()
        },
    ));
    entries
}

/// The config `createWorldInstance` writes before the request.
pub(super) fn create_entries(form: &Form) -> Vec<(&'static str, String)> {
    common_entries(form)
}

// ------------------------------------------------------------ Languages

/// `normalizeLanguageKey`.
pub(super) fn normalize_language_key(value: &str) -> String {
    let lower = value.trim().to_lowercase();
    lower
        .strip_prefix("language_")
        .unwrap_or(&lower)
        .to_string()
}

/// `normalizeProfileLanguageKeys`.
pub(crate) fn normalize_language_keys(values: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for value in values {
        let key = normalize_language_key(value);
        if key.is_empty() || keys.contains(&key) {
            continue;
        }
        keys.push(key);
        if keys.len() >= PROFILE_LIST_LIMIT {
            break;
        }
    }
    keys
}

/// `fallbackLanguageDisplayName`.
fn fallback_language_name(key: &str) -> String {
    FALLBACK_NAMES
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| (*v).to_string())
        .unwrap_or_else(|| key.to_uppercase())
}

/// `normalizeLanguageOptionsFromConfig`: `constants.LANGUAGE.SPOKEN_LANGUAGE_OPTIONS`
/// by name.
pub(super) fn language_options_from_config(config: &Value) -> Vec<(String, String)> {
    let Some(options) = config
        .get("constants")
        .and_then(|c| c.get("LANGUAGE"))
        .and_then(|l| l.get("SPOKEN_LANGUAGE_OPTIONS"))
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    let mut rows: Vec<(String, String)> = options
        .iter()
        .map(|(k, v)| {
            (
                normalize_language_key(k),
                v.as_str().map(|s| s.trim().to_string()).unwrap_or_default(),
            )
        })
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .collect();
    rows.sort_by_key(|(_, v)| v.to_lowercase());
    rows
}

/// `fallbackLanguageOptions`.
pub(super) fn fallback_language_options() -> Vec<(String, String)> {
    let mut keys: Vec<&str> = LANGUAGE_KEYS.to_vec();
    keys.sort_unstable();
    keys.into_iter()
        .map(|k| (k.to_string(), fallback_language_name(k)))
        .collect()
}

/// `languageOptionLabel`: `"{name} ({KEY})"`.
pub(super) fn language_option_label(key: &str, value: &str) -> String {
    let key = normalize_language_key(key);
    let value = if value.trim().is_empty() {
        fallback_language_name(&key)
    } else {
        value.trim().to_string()
    };
    if key.is_empty() {
        value
    } else {
        format!("{value} ({})", key.to_uppercase())
    }
}

/// `useSpokenLanguageSelection`: the options, then the selected keys the
/// options lack (as `KEY` rows), the label of each.
pub(crate) fn language_items(config: Option<&Value>, selected: &[String]) -> Vec<(String, String)> {
    let mut options = config.map(language_options_from_config).unwrap_or_default();
    if options.is_empty() {
        options = fallback_language_options();
    }
    let mut items: Vec<(String, String)> = selected
        .iter()
        .filter(|k| !options.iter().any(|(o, _)| o == *k))
        .map(|k| (k.clone(), language_option_label(k, &k.to_uppercase())))
        .collect();
    items.extend(
        options
            .iter()
            .map(|(k, v)| (k.clone(), language_option_label(k, v))),
    );
    items
}

/// `languageKeys`.
const LANGUAGE_KEYS: &[&str] = &[
    "eng", "kor", "rus", "spa", "por", "zho", "deu", "jpn", "fra", "swe", "nld", "pol", "dan",
    "nor", "ita", "tha", "fin", "hun", "ces", "tur", "ara", "ron", "vie", "ukr", "ase", "bfi",
    "dse", "fsl", "jsl", "kvk", "mlt", "ind", "hrv", "heb", "afr", "ben", "bul", "cmn", "cym",
    "ell", "est", "fil", "gla", "gle", "hin", "hmn", "hye", "isl", "lav", "lit", "ltz", "mar",
    "mkd", "msa", "sco", "slk", "slv", "tel", "mri", "wuu", "yue", "tws", "asf", "nzs", "gsg",
    "epo", "tok",
];

/// `fallbackLanguageDisplayNames`.
const FALLBACK_NAMES: &[(&str, &str)] = &[
    ("afr", "Afrikaans"),
    ("ara", "العربية"),
    ("ase", "American Sign Language"),
    ("asf", "Auslan (Australian Sign Language)"),
    ("ben", "বাংলা"),
    ("bfi", "British Sign Language"),
    ("bul", "български"),
    ("ces", "Čeština"),
    ("cmn", "官话"),
    ("cym", "Cymraeg"),
    ("dan", "Dansk"),
    ("deu", "Deutsch"),
    ("dse", "Nederlandse Gebarentaal"),
    ("ell", "Ελληνικά"),
    ("eng", "English"),
    ("epo", "Esperanto"),
    ("est", "eesti"),
    ("fil", "Filipino"),
    ("fin", "Suomi"),
    ("fra", "Français"),
    ("fsl", "langue des signes française"),
    ("gla", "Gàidhlig"),
    ("gle", "Gaeilge"),
    ("gsg", "Deutsche Gebärdensprache"),
    ("heb", "עברית"),
    ("hin", "हिन्दी"),
    ("hmn", "Hmoob"),
    ("hrv", "hrvatski"),
    ("hun", "Magyar"),
    ("hye", "հայերեն"),
    ("ind", "Bahasa Indonesia"),
    ("isl", "íslenska"),
    ("ita", "Italiano"),
    ("jpn", "日本語"),
    ("jsl", "日本手話"),
    ("kor", "한국어"),
    ("kvk", "한국 수화 언어"),
    ("lav", "Latviešu"),
    ("lit", "lietuvių"),
    ("ltz", "Lëtzebuergesch"),
    ("mar", "मराठी"),
    ("mkd", "македонски"),
    ("mlt", "Malti"),
    ("mri", "Māori"),
    ("msa", "Bahasa Melayu"),
    ("nld", "Nederlands"),
    ("nor", "Norsk"),
    ("nzs", "New Zealand Sign Language"),
    ("pol", "Polski"),
    ("por", "Português"),
    ("ron", "Română"),
    ("rus", "Русский"),
    ("sco", "Scots"),
    ("slk", "slovenčina"),
    ("slv", "slovenščina"),
    ("spa", "Español"),
    ("swe", "Svenska"),
    ("tel", "తెలుగు"),
    ("tha", "ภาษาไทย"),
    ("tok", "toki pona"),
    ("tur", "Türkçe"),
    ("tws", "潮州話"),
    ("ukr", "украї́нська"),
    ("vie", "Tiếng Việt"),
    ("wuu", "吳語"),
    ("yue", "廣東話"),
    ("zho", "中文"),
    ("zxx", "No linguistic content"),
];

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn normalizes_role_ids_and_returned_locations() {
        assert_eq!(parse_role_ids("grol_a, grol_b,, "), ["grol_a", "grol_b"]);
        assert_eq!(
            resolve_instance_location("wrld_base", &json!({"location": " wrld_direct:1 "})),
            "wrld_direct:1"
        );
        assert_eq!(
            resolve_instance_location("wrld_base", &json!({"id": "wrld_from_id:2"})),
            "wrld_from_id:2"
        );
        assert_eq!(
            resolve_instance_location("wrld_base", &json!({"instanceId": "3~region(eu)"})),
            "wrld_base:3~region(eu)"
        );
        assert_eq!(resolve_instance_location("", &json!({})), "");
    }

    #[test]
    fn builds_legacy_created_instance_from_sanitized_input() {
        let form = Form {
            instance_name: "Room #42!".into(),
            access_type: "friends".into(),
            region: "Japan".into(),
            strict: true,
            ..Form::default()
        };
        let created = build_legacy_created("wrld_test", &form, "usr_self", "00042");
        assert_eq!(
            created.location,
            "wrld_test:Room42~friends(usr_self)~region(jp)~strict"
        );
        assert_eq!(created.short_name, "");
        assert_eq!(created.secure_or_short_name, "");
        assert_eq!(created.access_type, "friends");
        assert_eq!(created.owner_id, "usr_self");
        assert!(created.url.contains("worldId=wrld_test"));
        assert!(created.url.contains("Room42~friends"));
    }

    #[test]
    fn legacy_seed_stands_in_for_an_empty_name() {
        let created = build_legacy_created("wrld_test", &Form::default(), "usr_self", "00042");
        assert_eq!(created.location, "wrld_test:00042~region(us)");
        assert_eq!(created.owner_id, "usr_self");
    }

    #[test]
    fn created_details_prefer_instance_metadata_over_fallback() {
        let created = build_created_details(
            "wrld_test:123~private(usr_owner)~region(eu)",
            &json!({
                "shortName": "short123",
                "secureName": "secure123",
                "accessType": "friends",
                "owner": {"id": "usr_nested_owner"},
            }),
            &Fallback {
                access_type: "invite".into(),
                owner_id: "usr_fallback".into(),
                group_id: String::new(),
            },
        );
        assert_eq!(
            created.location,
            "wrld_test:123~private(usr_owner)~region(eu)"
        );
        assert_eq!(created.short_name, "short123");
        assert_eq!(created.secure_or_short_name, "short123");
        assert_eq!(created.access_type, "friends");
        assert_eq!(created.owner_id, "usr_nested_owner");
        assert!(created.url.contains("shortName=short123"));
    }

    #[test]
    fn created_details_use_fallback_before_the_parsed_location() {
        let none = build_created_details(
            "wrld_test:126~private(usr_owner)~region(us)",
            &json!({}),
            &Fallback::default(),
        );
        assert_eq!(none.access_type, "invite");
        assert_eq!(none.owner_id, "usr_owner");
        let fallback = build_created_details(
            "wrld_test:127~private(usr_owner)~region(us)",
            &json!({}),
            &Fallback {
                access_type: "public".into(),
                owner_id: "usr_fallback".into(),
                group_id: String::new(),
            },
        );
        assert_eq!(fallback.access_type, "public");
        assert_eq!(fallback.owner_id, "usr_fallback");
    }

    fn translate(key: &str) -> String {
        match key {
            "dialog.new_instance.category_options.music_shows" => "音乐与演出",
            "dialog.new_instance.category_options.hangout" => "Hangout",
            "dialog.new_instance.vibe_options.18_plus" => "成人向",
            "dialog.new_instance.vibe_options.newcomer_friendly" => "欢迎新人",
            _ => "",
        }
        .to_string()
    }

    #[test]
    fn option_label_shows_the_name_then_its_translation() {
        assert_eq!(
            option_label("Music & Shows", OptionKind::Category, translate),
            "Music & Shows (音乐与演出)"
        );
        assert_eq!(
            option_label("18+", OptionKind::Vibe, translate),
            "18+ (成人向)"
        );
        assert_eq!(
            option_label("Newcomer Friendly", OptionKind::Vibe, translate),
            "Newcomer Friendly (欢迎新人)"
        );
    }

    #[test]
    fn option_label_is_the_name_when_the_translation_is_missing_or_identical() {
        assert_eq!(
            option_label("Hangout", OptionKind::Category, translate),
            "Hangout"
        );
        assert_eq!(
            option_label("Brand New Vibe", OptionKind::Vibe, translate),
            "Brand New Vibe"
        );
        assert_eq!(
            option_translation("Music & Shows", OptionKind::Category, translate),
            "音乐与演出"
        );
        assert_eq!(
            option_translation("Hangout", OptionKind::Category, translate),
            ""
        );
    }

    #[test]
    fn picks_only_the_offered_option_ids() {
        let options = vec![("a".to_string(), "A".to_string()), ("b".into(), "B".into())];
        let ids = ["b".to_string(), "x".to_string(), "a".to_string()];
        assert_eq!(pick_option_ids(&ids, &options), ["b", "a"]);
    }

    #[test]
    fn display_name_presets_are_unique_newest_first_and_capped() {
        let presets: Vec<String> = ["b", " a ", "b", ""].map(String::from).to_vec();
        assert_eq!(
            normalize_display_name_presets(&presets, "c"),
            ["c", "b", "a"]
        );
        assert_eq!(prepend_display_name_preset(&presets, "a"), ["a", "b"]);
        assert_eq!(prepend_display_name_preset(&presets, "  "), ["b", "a"]);
        let many: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        assert_eq!(normalize_display_name_presets(&many, "").len(), 10);
    }

    #[test]
    fn the_follow_up_depends_on_the_game() {
        assert_eq!(resolve_after_create(true, true), AfterCreate::OpenInGame);
        assert_eq!(resolve_after_create(true, false), AfterCreate::SelfInvite);
        assert_eq!(resolve_after_create(false, true), AfterCreate::None);
    }

    #[test]
    fn normalizes_form_values() {
        assert_eq!(normalize_minimum_avatar_performance("Medium"), "Medium");
        assert_eq!(normalize_minimum_avatar_performance("None"), "");
        assert_eq!(normalize_region("eu"), "Europe");
        assert_eq!(normalize_region("moon"), "");
        assert_eq!(normalize_access_type(" friends+ "), "friends+");
        assert_eq!(normalize_group_access_type("plus"), "plus");
        let seed = Seed {
            group_id: " grp_1 ".into(),
            access_type: "public".into(),
            region: "jp".into(),
            group_name: " G ".into(),
            group_access_type: "members".into(),
        };
        let seed = normalize_seed(Some(&seed));
        assert_eq!(seed.access_type, "group");
        assert_eq!(seed.group_id, "grp_1");
        assert_eq!(seed.region, "Japan");
        assert_eq!(seed.group_name, "G");
        assert_eq!(seed.group_access_type, "members");
    }

    #[test]
    fn language_options_come_from_the_config_else_the_fallback() {
        let config = json!({"constants": {"LANGUAGE": {"SPOKEN_LANGUAGE_OPTIONS": {
            "language_eng": "English", "deu": "Deutsch"}}}});
        assert_eq!(
            language_options_from_config(&config),
            [
                ("deu".to_string(), "Deutsch".to_string()),
                ("eng".into(), "English".into())
            ]
        );
        let items = language_items(None, &["xyz".to_string()]);
        assert_eq!(items[0], ("xyz".to_string(), "XYZ (XYZ)".to_string()));
        assert!(items.contains(&("eng".to_string(), "English (ENG)".to_string())));
        assert_eq!(
            normalize_language_keys(&["Language_ENG".into(), "eng".into()]),
            ["eng"]
        );
    }

    fn group(privacy: Option<&str>, permissions: Option<&[&str]>) -> GroupOption {
        GroupOption {
            id: "grp_1".into(),
            name: "One".into(),
            privacy: privacy.map(str::to_string),
            permissions: permissions.map(|p| p.iter().map(|s| s.to_string()).collect()),
        }
    }

    #[test]
    fn each_access_type_needs_its_create_permission() {
        let plus = group(None, Some(&["group-instance-plus-create"]));
        assert!(can_create_group_instance(Some(&plus), "plus"));
        assert!(!can_create_group_instance(Some(&plus), "members"));
        assert!(!can_create_group_instance(Some(&plus), "public"));
        let all = group(None, Some(&["*"]));
        for access in ["members", "plus", "public"] {
            assert!(can_create_group_instance(Some(&all), access));
        }
        let private = group(Some("private"), Some(&["*"]));
        assert!(!can_create_group_instance(Some(&private), "public"));
        assert!(can_create_group_instance(Some(&private), "plus"));
        assert!(can_create_group_instance(
            Some(&group(None, None)),
            "public"
        ));
        assert!(can_create_group_instance(None, "members"));
        assert!(!is_instance_creatable_group(&group(
            None,
            Some(&["group-members-manage"])
        )));
        assert!(is_instance_creatable_group(&group(
            None,
            Some(&["group-instance-open-create"])
        )));
    }

    #[test]
    fn group_options_drop_permissions_when_they_are_degraded() {
        let overview = |permissions_degraded| UserGroupsOverviewOutput {
            current_user_id: "usr_self".into(),
            groups: vec![vrcx_0_application::social::UserGroupsOverviewGroup {
                group_id: "grp_1".into(),
                name: "One".into(),
                short_code: None,
                icon_url: None,
                member_count: None,
                privacy: Some("default".into()),
                permissions: vec!["group-members-manage".into()],
            }],
            permissions_degraded,
        };
        assert_eq!(
            instance_group_options(overview(false)),
            [group(Some("default"), Some(&["group-members-manage"]))]
        );
        let degraded = instance_group_options(overview(true));
        assert_eq!(degraded[0].permissions, None);
        assert!(is_instance_creatable_group(&degraded[0]));
    }

    #[test]
    fn the_details_summary_joins_the_set_values() {
        assert_eq!(
            details_summary(
                Some("Watch Party".into()),
                vec!["English (ENG)".into()],
                vec!["Chill".into()],
                " Bring\nsnacks ",
            ),
            "Watch Party \u{b7} English (ENG) \u{b7} Chill \u{b7} Bring snacks"
        );
        assert_eq!(details_summary(None, Vec::new(), Vec::new(), "  "), "");
    }

    #[test]
    fn defaults_follow_the_stored_values_and_the_seed() {
        let options = crate::dialogs::world::CreateOptions {
            categories: vec![("c1".into(), "One".into()), ("c2".into(), "Two".into())],
            vibes: vec![("v1".into(), "V".into())],
        };
        let stored = Stored {
            access_type: "friends".into(),
            region: "eu".into(),
            group_id: "grp_a".into(),
            group_access_type: "bad".into(),
            queue_enabled: true,
            category_id: "gone".into(),
            vibe_ids: vec!["v1".into(), "v9".into()],
            display_name: "Mine".into(),
            display_name_presets: vec!["Old".into()],
            ..Stored::default()
        };
        let groups = vec![GroupOption {
            id: "grp_a".into(),
            name: "Alpha".into(),
            ..GroupOption::default()
        }];
        let form = build_defaults(&stored, None, &groups, Some(&options), "usr_me");
        assert_eq!(form.access_type, "friends");
        assert_eq!(form.region, "Europe");
        assert_eq!(form.group_name, "Alpha");
        assert_eq!(form.group_access_type, "plus");
        assert_eq!(form.category_id, "c1");
        assert_eq!(form.vibe_ids, ["v1"]);
        assert_eq!(form.display_name_presets, ["Mine", "Old"]);
        assert_eq!(form.legacy_user_id, "usr_me");

        let seed = Seed {
            group_id: "grp_z".into(),
            region: "jp".into(),
            ..Seed::default()
        };
        let form = build_defaults(&Stored::default(), Some(&seed), &[], None, "usr_me");
        assert_eq!(form.access_type, "group");
        assert_eq!(form.group_id, "grp_z");
        assert_eq!(form.region, "Japan");
        let bare = build_defaults(&Stored::default(), None, &[], None, "");
        assert_eq!(
            (bare.access_type.as_str(), bare.region.as_str()),
            ("public", "US West")
        );
    }

    #[test]
    fn drafts_skip_the_own_user_id() {
        let form = Form {
            legacy_user_id: "usr_me".into(),
            ..Form::default()
        };
        let entries = draft_entries(&form, "usr_me");
        assert!(entries.contains(&("instanceDialogUserId", String::new())));
        assert!(entries.contains(&("instanceDialogQueueEnabled", "true".to_string())));
        assert!(entries.contains(&("instanceDialogVibeIds", "[]".to_string())));
        assert!(!create_entries(&form)
            .iter()
            .any(|(k, _)| *k == "instanceDialogUserId"));
    }
}
