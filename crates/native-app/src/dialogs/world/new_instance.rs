//! `WorldNewInstanceDialog` and `useWorldInstanceActions`: the new instance
//! form (Normal and Legacy tabs) behind the world dialog's "New instance"
//! items, the create flow and what follows it (self invite, open in game,
//! the launch dialog), and the actions on a legacy instance (copy URL, self
//! invite, invite, launch, open in game).
//!
//! Nothing goes out until the user clicks Create (or a legacy action
//! button); the form is saved to the config as a draft while it is edited,
//! as the web does.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    div, prelude::*, AnyElement, AnyWindowHandle, App, Context, Entity, FontWeight, IntoElement,
    RenderOnce, SharedString, Size, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use serde_json::Value;
use vrcx_0_application::game::{InstanceLaunchInput, InstanceLaunchMode, InstanceLaunchOutcome};
use vrcx_0_application::social::UserGroupsOverviewInput;
use vrcx_0_contracts::vrchat_requests::{InstanceCreateRequest, InstanceCreateType};
use vrcx_0_native_kit::components::{
    icon, tab_stop_with, Activate, Button, ButtonSize, ButtonVariant, Checkbox, Expandable, Ring,
    SelectTrigger, Tabs,
};
use vrcx_0_native_kit::forms::{field, field_description, field_row, label};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{input_state, text_area, text_input, textarea_state};
use vrcx_0_native_kit::overlay::{Align, DropdownMenu, MenuEntry, MenuItem, Select};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css_size, px};
use vrcx_0_native_kit::theme::{radius_lg, radius_md, text, theme};

use super::instance_model::{
    api_group_access_type, api_minimum_avatar_performance, api_region, api_type,
    build_created_details, build_defaults, build_legacy_created, can_create_group_instance,
    create_entries, details_summary, draft_entries, group_label, instance_group_options,
    is_instance_creatable_group, language_items, normalize_display_name,
    normalize_minimum_avatar_performance, option_label, option_translation, parse_role_ids,
    pick_option_ids, prepend_display_name_preset, resolve_after_create, resolve_instance_location,
    AfterCreate, Created, Fallback, Form, GroupOption, OptionKind, Seed, Stored, DESCRIPTION_MAX,
    DISPLAY_NAME_KEY, DISPLAY_NAME_MAX, DISPLAY_NAME_PRESETS_KEY, LANGUAGE_LIMIT, VIBE_LIMIT,
};
use super::{actions, response_json, CreateOptions, WorldDialog};
use crate::backend::Backend;
use crate::dialogs::chrome::band;
use crate::dialogs::host;
use crate::dialogs::instance_invite::{self, InviteTarget};
use crate::entity::actions::{copy_text, launch_location, toast};
use crate::roster::Place;
use crate::session::Session;

const DIALOG: &str = "world-new-instance";

/// Whether the Legacy tab is showing: the dialog is narrower there
/// (`sm:max-w-[min(92vw,32rem)]` against `min(92vw,52rem)`).
static LEGACY_TAB: AtomicBool = AtomicBool::new(false);

fn dialog_width(viewport: Size<gpui::Pixels>) -> f32 {
    let vw = f32::from(viewport.width);
    if vw < 640. {
        return vw - 32.;
    }
    let max = if LEGACY_TAB.load(Ordering::Relaxed) {
        512.
    } else {
        832.
    };
    (vw * 0.92).min(max)
}

// ------------------------------------------------------------ Opening

/// `openNewInstanceDialog(requestedFollowUp, seed)`: loads the defaults and
/// the group and category lists, then opens the form.
pub(super) fn begin(
    world: &Entity<WorldDialog>,
    follow_up: bool,
    seed: Option<Seed>,
    window: &mut Window,
    cx: &mut App,
) {
    let (session, world_id, world_name, idle) = {
        let d = world.read(cx);
        let name = [
            super::s(d.world.as_ref(), "name"),
            super::s(d.world.as_ref(), "id"),
        ]
        .into_iter()
        .find(|v| !v.is_empty())
        .unwrap_or("")
        .to_string();
        let idle = !d.busy() && !d.new_instance_loading;
        (d.session.clone(), d.world_id(), name, idle)
    };
    if world_id.is_empty() || !idle {
        return;
    }
    let (backend, user_id, endpoint, game_running) = {
        let s = session.read(cx);
        (
            s.backend.clone(),
            s.user_id.to_string(),
            s.endpoint.clone(),
            s.game_running,
        )
    };
    let Some(backend) = backend else {
        return;
    };
    let handle = window.window_handle();
    let world = world.clone();
    let uid = user_id.clone();
    world.update(cx, |d, _| d.new_instance_loading = true);
    cx.spawn(async move |cx| {
        let loaded = backend
            .call_async(move |h| async move { load(h, uid, endpoint).await })
            .await;
        cx.update(|cx| {
            world.update(cx, |d, _| d.new_instance_loading = false);
            let Some(loaded) = loaded else {
                return;
            };
            // Dropped if that world dialog was closed or replaced, or the
            // account changed, while the lists loaded.
            let same_world =
                super::is_current(world.entity_id(), cx) && world.read(cx).world_id() == world_id;
            if !same_world || session.read(cx).user_id != user_id {
                return;
            }
            let after = resolve_after_create(follow_up, game_running);
            let form = build_defaults(
                &loaded.stored,
                seed.as_ref(),
                &loaded.groups,
                loaded.options.as_ref(),
                &user_id,
            );
            let _ = cx.update_window(handle, |_, window, cx| {
                let dialog = cx.new(|cx| {
                    NewInstanceDialog::new(
                        Init {
                            world,
                            session,
                            world_id,
                            world_name,
                            user_id,
                            form,
                            after,
                            options: loaded.options,
                            groups: loaded.groups,
                            config: loaded.config,
                        },
                        window,
                        cx,
                    )
                });
                LEGACY_TAB.store(false, Ordering::Relaxed);
                let footer = dialog.clone();
                host::open(
                    DIALOG,
                    dialog,
                    host::DialogSpec::popover(dialog_width)
                        .footer(move |_, cx| footer_bar(&footer, cx)),
                    window,
                    cx,
                );
            });
        });
    })
    .detach();
}

struct Loaded {
    stored: Stored,
    options: Option<CreateOptions>,
    groups: Vec<GroupOption>,
    config: Option<Value>,
}

fn string_array(raw: &str) -> Vec<String> {
    serde_json::from_str::<Value>(raw)
        .ok()
        .and_then(|v| {
            v.as_array().map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
        })
        .unwrap_or_default()
}

/// `loadNewInstanceDefaults`: the config reads, the user's groups and the
/// category and vibe options.
async fn load(
    h: std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>,
    user_id: String,
    endpoint: String,
) -> Loaded {
    let stored = Stored {
        access_type: h.config_string("instanceDialogAccessType", "public"),
        region: h.config_string("instanceRegion", "US West"),
        group_id: h.config_string("instanceDialogGroupId", ""),
        group_access_type: h.config_string("instanceDialogGroupAccessType", "plus"),
        minimum_avatar_performance: h.config_string("instanceDialogMinimumAvatarPerformance", ""),
        age_gate: h.config_bool("instanceDialogAgeGate", false),
        queue_enabled: h.config_bool("instanceDialogQueueEnabled", true),
        display_name: h.config_string(DISPLAY_NAME_KEY, ""),
        display_name_presets: string_array(&h.config_string(DISPLAY_NAME_PRESETS_KEY, "[]")),
        description: h.config_string("instanceDialogDescription", ""),
        category_id: h.config_string("instanceDialogCategoryId", ""),
        vibe_ids: string_array(&h.config_string("instanceDialogVibeIds", "[]")),
        languages: string_array(&h.config_string("instanceDialogLanguages", "[]")),
        instance_name: h.config_string("instanceDialogInstanceName", ""),
        legacy_user_id: h.config_string("instanceDialogUserId", ""),
    };
    // `loadNewInstanceGroups`.
    let groups = if user_id.is_empty() {
        Vec::new()
    } else {
        h.groups()
            .user_groups_overview(UserGroupsOverviewInput {
                current_user_id: user_id,
                endpoint,
            })
            .await
            .map(instance_group_options)
            .unwrap_or_default()
    };
    // `loadInstanceCreateOptions`.
    let options = h
        .vrchat_remote()
        .instance_create_options()
        .await
        .ok()
        .map(|o| CreateOptions {
            categories: o.categories.into_iter().map(|c| (c.id, c.name)).collect(),
            vibes: o.vibes.into_iter().map(|c| (c.id, c.name)).collect(),
        });
    // `useVrchatConfigStore`: the spoken language options.
    let config = match h.vrchat_config().get().await {
        Ok(response) => serde_json::from_str::<Value>(&response.data).ok(),
        Err(_) => None,
    };
    Loaded {
        stored,
        options,
        groups,
        config,
    }
}

// ------------------------------------------------------------ The dialog

struct Init {
    world: Entity<WorldDialog>,
    session: Entity<Session>,
    world_id: String,
    world_name: String,
    user_id: String,
    form: Form,
    after: AfterCreate,
    options: Option<CreateOptions>,
    groups: Vec<GroupOption>,
    config: Option<Value>,
}

pub(super) struct NewInstanceDialog {
    world: Entity<WorldDialog>,
    session: Entity<Session>,
    world_id: String,
    world_name: String,
    user_id: String,
    form: Form,
    after: AfterCreate,
    options: Option<CreateOptions>,
    groups: Vec<GroupOption>,
    config: Option<Value>,
    /// `legacySeed`.
    seed: String,
    /// Whether the Instance Details section is open (collapsed on each open
    /// and on a tab change, as the web's `Collapsible`).
    details_open: bool,
    display_name: Entity<InputState>,
    description: Entity<TextareaState>,
    role_ids: Entity<InputState>,
    group_input: Entity<InputState>,
    instance_name: Entity<InputState>,
    legacy_user: Entity<InputState>,
    _subs: Vec<Subscription>,
}

/// `String((99999 * Math.random() + 1).toFixed(0)).padStart(5, '0')`.
fn random_seed() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64 ^ d.as_secs().wrapping_mul(2_654_435_761))
        .unwrap_or(1);
    format!("{:05}", 1 + nanos % 99_999)
}

impl NewInstanceDialog {
    fn new(init: Init, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = init.form;
        let display_name = input_state("", &form.display_name, window, cx);
        let description = textarea_state("", window, cx);
        description.update(cx, |s, cx| {
            s.set_value(form.description.clone(), window, cx)
        });
        let role_ids = input_state("", &form.role_ids, window, cx);
        let group_input = input_state("", &form.group_id, window, cx);
        let instance_name = input_state("", &form.instance_name, window, cx);
        let legacy_user = input_state("", &form.legacy_user_id, window, cx);

        let mut subs = vec![cx.observe(&init.world, |_, _, cx| cx.notify())];
        macro_rules! watch {
            ($state:expr, $apply:expr) => {
                subs.push(cx.subscribe_in(
                    &$state,
                    window,
                    |this: &mut Self, state, ev: &InputEvent, window, cx| {
                        if matches!(ev, InputEvent::Change) {
                            let value = state.read(cx).value().to_string();
                            ($apply)(this, value, window, cx);
                            this.changed(cx);
                        }
                    },
                ));
            };
        }
        watch!(
            display_name,
            |this: &mut Self, v: String, window: &mut Window, cx: &mut Context<Self>| {
                let kept = clamp(&v, DISPLAY_NAME_MAX);
                if kept != v {
                    this.display_name
                        .update(cx, |s, cx| s.set_value(kept.clone(), window, cx));
                }
                this.form.display_name = kept;
            }
        );
        subs.push(cx.subscribe_in(
            &description,
            window,
            |this: &mut Self, state, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    let raw = state.read(cx).value().to_string();
                    let v = clamp(&raw, DESCRIPTION_MAX);
                    if v != raw {
                        state.update(cx, |s, cx| s.set_value(v.clone(), window, cx));
                    }
                    this.form.description = v;
                    this.changed(cx);
                }
            },
        ));
        watch!(role_ids, |this: &mut Self,
                          v: String,
                          _: &mut Window,
                          _: &mut Context<Self>| {
            this.form.role_ids = v;
        });
        watch!(
            group_input,
            |this: &mut Self, v: String, _: &mut Window, _: &mut Context<Self>| {
                // A typed group id: `patchForm({ groupId, groupName: '', roleIds: '' })`.
                this.form.group_id = v;
                this.form.group_name = String::new();
                this.form.role_ids = String::new();
            }
        );
        watch!(
            instance_name,
            |this: &mut Self, v: String, window: &mut Window, cx: &mut Context<Self>| {
                let clean: String = v.chars().filter(char::is_ascii_alphanumeric).collect();
                if clean != v {
                    this.instance_name
                        .update(cx, |s, cx| s.set_value(clean.clone(), window, cx));
                }
                this.form.instance_name = clean;
            }
        );
        watch!(
            legacy_user,
            |this: &mut Self, v: String, _: &mut Window, _: &mut Context<Self>| {
                this.form.legacy_user_id = v;
            }
        );

        Self {
            world: init.world,
            session: init.session,
            world_id: init.world_id,
            world_name: init.world_name,
            user_id: init.user_id,
            form,
            after: init.after,
            options: init.options,
            groups: init.groups,
            config: init.config,
            seed: random_seed(),
            details_open: false,
            display_name,
            description,
            role_ids,
            group_input,
            instance_name,
            legacy_user,
            _subs: subs,
        }
    }

    /// `patchForm`'s `onChange`: `saveNewInstanceDraft`.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let entries = draft_entries(&self.form, &self.user_id);
        self.session.update(cx, |s, cx| s.set_config(entries, cx));
        cx.notify();
    }

    fn submitting(&self, cx: &App) -> bool {
        self.world.read(cx).busy()
    }

    fn set_tab(&mut self, legacy: bool, cx: &mut Context<Self>) {
        self.form.legacy = legacy;
        self.details_open = false;
        LEGACY_TAB.store(legacy, Ordering::Relaxed);
        self.changed(cx);
    }

    /// `patchGroupId`.
    fn pick_group(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = self
            .groups
            .iter()
            .find(|g| g.id == id)
            .map(group_label)
            .unwrap_or_default();
        self.form.group_name = if name.is_empty() {
            id.to_string()
        } else {
            name
        };
        self.form.group_id = id.to_string();
        self.form.role_ids = String::new();
        self.role_ids
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.changed(cx);
    }

    /// `resetNormalTab`.
    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keep = self.form.clone();
        self.form = Form {
            display_name_presets: keep.display_name_presets,
            instance_name: keep.instance_name,
            legacy_user_id: keep.legacy_user_id,
            strict: keep.strict,
            legacy: keep.legacy,
            category_id: self
                .options
                .as_ref()
                .and_then(|o| o.categories.first().map(|(id, _)| id.clone()))
                .unwrap_or_default(),
            ..Form::default()
        };
        self.display_name
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.description
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.role_ids
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.group_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.changed(cx);
    }

    /// `selectedGroup`: the chosen group, when it is one of the loaded ones.
    fn selected_group(&self) -> Option<&GroupOption> {
        self.groups.iter().find(|g| g.id == self.form.group_id)
    }

    /// A group instance whose access type the chosen group does not let us
    /// create.
    fn create_blocked(&self) -> bool {
        self.form.access_type == "group"
            && !can_create_group_instance(self.selected_group(), &self.form.group_access_type)
    }

    /// The legacy tab's computed instance (`legacyCreated`).
    fn legacy_created(&self) -> Option<Created> {
        (self.form.legacy && !self.world_id.is_empty())
            .then(|| build_legacy_created(&self.world_id, &self.form, &self.user_id, &self.seed))
    }

    /// The Create button: `commitDisplayNamePreset`, then `createWorldInstance`.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.form.legacy || self.submitting(cx) || self.create_blocked() {
            return;
        }
        let name = normalize_display_name(&self.form.display_name);
        if !name.is_empty() {
            self.form.display_name_presets =
                prepend_display_name_preset(&self.form.display_name_presets, &name);
            self.form.display_name = name.clone();
            save_preset(&self.session, name, cx);
        }
        self.changed(cx);
        let ctx = CreateCtx {
            world: self.world.clone(),
            session: self.session.clone(),
            world_id: self.world_id.clone(),
            user_id: self.user_id.clone(),
            after: self.after,
            options: self.options.clone(),
        };
        create(ctx, self.form.clone(), window, cx);
    }
}

/// `String.prototype.slice` to `max` characters.
fn clamp(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

/// `saveNewInstanceDisplayNamePreset`: the presets are read from the config
/// so another window's list is kept.
fn save_preset(session: &Entity<Session>, name: String, cx: &mut App) {
    let Some(backend) = session.read(cx).backend.clone() else {
        return;
    };
    let session = session.clone();
    cx.spawn(async move |cx| {
        let wanted = name.clone();
        let entries = backend
            .call(move |h| {
                let current = string_array(&h.config_string(DISPLAY_NAME_PRESETS_KEY, "[]"));
                let next = prepend_display_name_preset(&current, &wanted);
                vec![
                    (DISPLAY_NAME_KEY, wanted),
                    (
                        DISPLAY_NAME_PRESETS_KEY,
                        serde_json::to_string(&next).unwrap_or_else(|_| "[]".into()),
                    ),
                ]
            })
            .await;
        if let Some(entries) = entries {
            cx.update(|cx| session.update(cx, |s, cx| s.set_config(entries, cx)));
        }
    })
    .detach();
}

// ------------------------------------------------------------ Creating

#[derive(Clone)]
struct CreateCtx {
    world: Entity<WorldDialog>,
    session: Entity<Session>,
    world_id: String,
    user_id: String,
    after: AfterCreate,
    options: Option<CreateOptions>,
}

enum CreateFailure {
    /// The instance exists but VRChat gave no launch location.
    NoLocation,
    Message(String),
}

/// `vrchatInstanceRepository.createInstance`, `resolveInstanceLocation` and
/// `resolveCreatedInstanceDetails`.
async fn create_request(
    h: std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>,
    ctx: CreateInput,
) -> Result<Created, CreateFailure> {
    let form = &ctx.form;
    let ty = api_type(&form.access_type);
    let owner = match ty {
        InstanceCreateType::Public => String::new(),
        InstanceCreateType::Group => form.group_id.trim().to_string(),
        _ => ctx.user_id.trim().to_string(),
    };
    if owner.is_empty() && ty != InstanceCreateType::Public {
        return Err(CreateFailure::Message(
            "InstanceRepository.createInstance requires an owner id for private instances.".into(),
        ));
    }
    let group = ty == InstanceCreateType::Group;
    let display_name = form.display_name.trim().to_string();
    let description = form.description.trim().to_string();
    let category = pick_option_ids(
        std::slice::from_ref(&form.category_id),
        ctx.options
            .as_ref()
            .map(|o| o.categories.as_slice())
            .unwrap_or(&[]),
    )
    .into_iter()
    .next()
    .unwrap_or_default();
    let vibes = pick_option_ids(
        &form.vibe_ids,
        ctx.options
            .as_ref()
            .map(|o| o.vibes.as_slice())
            .unwrap_or(&[]),
    );
    let request = InstanceCreateRequest {
        r#type: ty,
        can_request_invite: form.access_type == "invite+",
        world_id: ctx.world_id.clone(),
        owner_id: (!owner.is_empty()).then_some(owner),
        region: api_region(&form.region),
        group_access_type: group.then(|| api_group_access_type(&form.group_access_type)),
        queue_enabled: group.then_some(form.queue_enabled),
        role_ids: (group && form.group_access_type == "members")
            .then(|| parse_role_ids(&form.role_ids)),
        age_gate: (group && form.age_gate).then_some(true),
        display_name: (!display_name.is_empty()).then_some(display_name),
        description: (!description.is_empty()).then_some(description),
        category_id: (!category.is_empty()).then_some(category),
        vibe_ids: (!vibes.is_empty()).then_some(vibes),
        languages: (!form.languages.is_empty()).then(|| form.languages.clone()),
        minimum_avatar_performance: if group {
            api_minimum_avatar_performance(&form.minimum_avatar_performance)
        } else {
            None
        },
    };
    let response = h
        .vrchat_remote()
        .instance_create(request)
        .await
        .map_err(|e| CreateFailure::Message(e.to_string()))?;
    let json = response_json(&response, "VRChat instance request failed")
        .map_err(CreateFailure::Message)?;
    let location = resolve_instance_location(&ctx.world_id, &json);
    if location.is_empty() {
        return Err(CreateFailure::NoLocation);
    }
    // `resolveCreatedInstanceDetails`: the short name, when the response
    // has none.
    let parsed = vrcx_0_core::location::parse_location(&location);
    let mut source = json.clone();
    let has_short = json
        .get("shortName")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty());
    if !parsed.world_id.is_empty() && !parsed.instance_id.is_empty() && !has_short {
        let fetched = h
            .vrchat_remote()
            .instance_short_name(
                parsed.world_id.clone(),
                parsed.instance_id.clone(),
                String::new(),
            )
            .await
            .ok()
            .and_then(|r| response_json(&r, "VRChat instance request failed").ok());
        if let (Some(fetched), Some(map)) = (fetched, source.as_object_mut()) {
            map.insert(
                "shortName".into(),
                fetched.get("shortName").cloned().unwrap_or(Value::Null),
            );
            map.insert(
                "secureName".into(),
                fetched.get("secureName").cloned().unwrap_or(Value::Null),
            );
        }
    }
    let group_owned = form.access_type == "group";
    let group_id = if group_owned {
        form.group_id.trim().to_string()
    } else {
        String::new()
    };
    Ok(build_created_details(
        &location,
        &source,
        &Fallback {
            access_type: if form.access_type.is_empty() {
                "public".into()
            } else {
                form.access_type.clone()
            },
            owner_id: if group_owned {
                group_id.clone()
            } else {
                ctx.user_id.clone()
            },
            group_id,
        },
    ))
}

struct CreateInput {
    form: Form,
    world_id: String,
    user_id: String,
    options: Option<CreateOptions>,
}

/// `createWorldInstance`.
fn create(ctx: CreateCtx, form: Form, window: &mut Window, cx: &mut App) {
    if form.access_type == "group" && form.group_id.trim().is_empty() {
        toast(
            ToastKind::Error,
            t(
                "dialog.world.error.group_id_is_required_for_group_instances",
                cx,
            ),
            cx,
        );
        return;
    }
    if !actions::begin(&ctx.world, "new-instance", cx) {
        return;
    }
    host::set_busy(DIALOG, true, cx);
    ctx.session
        .update(cx, |s, cx| s.set_config(create_entries(&form), cx));
    let Some(backend) = ctx.session.read(cx).backend.clone() else {
        actions::end(&ctx.world, cx);
        host::set_busy(DIALOG, false, cx);
        return;
    };
    let handle = window.window_handle();
    let input = CreateInput {
        form,
        world_id: ctx.world_id.clone(),
        user_id: ctx.user_id.clone(),
        options: ctx.options.clone(),
    };
    cx.spawn(async move |cx| {
        let result = backend
            .call_async(move |h| create_request(h, input))
            .await
            .unwrap_or_else(|| Err(CreateFailure::Message("runtime stopped".into())));
        let created = cx.update(|cx| {
            actions::end(&ctx.world, cx);
            host::set_busy(DIALOG, false, cx);
            match result {
                Err(failure) => {
                    let text = match failure {
                        CreateFailure::NoLocation => t(
                            "dialog.world.label.the_instance_was_created_but_vrchat_did_not_return_a_launch_location",
                            cx,
                        )
                        .to_string(),
                        CreateFailure::Message(m) if m.trim().is_empty() => {
                            t("message.instance.create_failed", cx).to_string()
                        }
                        CreateFailure::Message(m) => m,
                    };
                    toast(ToastKind::Error, text, cx);
                    None
                }
                Ok(created) => {
                    // `isCurrentWorldTarget`: the dialog moved on.
                    if ctx.world.read(cx).world_id() != ctx.world_id {
                        toast(
                            ToastKind::Success,
                            t("dialog.world.success.instance_created", cx),
                            cx,
                        );
                        return None;
                    }
                    let _ = cx.update_window(handle, |_, window, cx| {
                        host::close(DIALOG, window, cx);
                    });
                    Some(created)
                }
            }
        });
        let Some(created) = created else {
            return;
        };
        follow_up(&ctx, &backend, created, handle, cx).await;
    })
    .detach();
}

/// What follows a created instance: the self invite or the open in game
/// (`afterCreateAction`), else the launch dialog.
async fn follow_up(
    ctx: &CreateCtx,
    backend: &Backend,
    created: Created,
    handle: AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) {
    let launch = |cx: &mut gpui::AsyncApp| {
        cx.update(|cx| {
            let _ = cx.update_window(handle, |_, window, cx| {
                launch_created(&ctx.world, &created, window, cx)
            });
        });
    };
    match ctx.after {
        AfterCreate::SelfInvite => {
            if !is_concrete(&created.location) {
                cx.update(|cx| {
                    toast(
                        ToastKind::Error,
                        t(
                            "dialog.world.label.instance_created_but_the_new_instance_location_is_not_inviteable",
                            cx,
                        ),
                        cx,
                    )
                });
                launch(cx);
                return;
            }
            match self_invite_request(backend, &created).await {
                Ok(()) => cx.update(|cx| {
                    toast(
                        ToastKind::Success,
                        t(
                            "dialog.world.success.instance_created_and_self_invite_sent",
                            cx,
                        ),
                        cx,
                    )
                }),
                Err(message) => {
                    cx.update(|cx| {
                        let text = if message.is_empty() {
                            t(
                                "dialog.world.toast.instance_created_but_self_invite_failed",
                                cx,
                            )
                        } else {
                            t_with(
                                "dialog.world.toast.instance_created_but_self_invite_failed_value",
                                &[("value", message)],
                                cx,
                            )
                        };
                        toast(ToastKind::Error, text, cx);
                    });
                    launch(cx);
                }
            }
        }
        AfterCreate::OpenInGame => {
            if let Err(message) = open_in_game_request(backend, &created, cx).await {
                cx.update(|cx| {
                    let text = if message.is_empty() {
                        t("dialog.world.toast.failed_to_open_instance_in_vrchat", cx).to_string()
                    } else {
                        message
                    };
                    toast(ToastKind::Error, text, cx);
                });
                launch(cx);
            }
        }
        AfterCreate::None => {
            cx.update(|cx| {
                toast(
                    ToastKind::Success,
                    t("dialog.world.success.instance_created", cx),
                    cx,
                )
            });
            launch(cx);
        }
    }
}

fn is_concrete(location: &str) -> bool {
    let place = Place::parse(location);
    !place.world_id.is_empty() && !place.instance_id.is_empty()
}

/// `runJoinAction` (`appVrchatInstanceJoin`).
async fn join(
    backend: &Backend,
    location: String,
    short_name: String,
    mode: InstanceLaunchMode,
) -> Result<InstanceLaunchOutcome, String> {
    backend
        .call_async(move |h| async move {
            h.instance_launch()
                .join(InstanceLaunchInput {
                    location: location.trim().to_string(),
                    short_name: short_name.trim().to_string(),
                    mode,
                })
                .await
                .map_err(|e| e.to_string())
        })
        .await
        .unwrap_or_else(|| Err("runtime stopped".into()))
}

/// `selfInviteToInstance(location, shortName)`: the failure is the reason.
async fn self_invite_request(backend: &Backend, created: &Created) -> Result<(), String> {
    let place = Place::parse(&created.location);
    if place.world_id.is_empty() || place.instance_id.is_empty() {
        return Err("Cannot self invite: location is not a concrete instance.".into());
    }
    let token = if created.token().is_empty() {
        place.short_name.clone()
    } else {
        created.token()
    };
    match join(
        backend,
        launch_location(&created.location),
        token,
        InstanceLaunchMode::SelfInviteOnly,
    )
    .await?
    {
        InstanceLaunchOutcome::SelfInvited => Ok(()),
        InstanceLaunchOutcome::Failed { reason } => Err(reason),
        InstanceLaunchOutcome::Opened => Err("VRChat action failed.".into()),
    }
}

/// `openCreatedInstanceInGameRequest`: the launch URL, else a self invite
/// with the two toasts.
async fn open_in_game_request(
    backend: &Backend,
    created: &Created,
    cx: &mut gpui::AsyncApp,
) -> Result<(), String> {
    let location = created.location.trim().to_string();
    let token = if created.token().is_empty() {
        Place::parse(&location).short_name
    } else {
        created.token()
    };
    let opened = location.contains(':')
        && matches!(
            join(backend, location, token, InstanceLaunchMode::OpenOnly).await,
            Ok(InstanceLaunchOutcome::Opened)
        );
    if opened {
        cx.update(|cx| {
            toast(
                ToastKind::Success,
                t("dialog.world.success.vrchat_launch_request_sent", cx),
                cx,
            )
        });
        return Ok(());
    }
    self_invite_request(backend, created).await?;
    cx.update(|cx| {
        toast(
            ToastKind::Warning,
            t(
                "dialog.world.error.failed_open_instance_in_vrchat_falling_back_to_self_invite",
                cx,
            ),
            cx,
        );
        toast(ToastKind::Success, t("message.invite.self_sent", cx), cx);
    });
    Ok(())
}

/// `launchCreatedInstance`: `showLaunchDialog(location, ...)`
/// (`LaunchDialogHost`).
fn launch_created(
    world: &Entity<WorldDialog>,
    created: &Created,
    window: &mut Window,
    cx: &mut App,
) {
    if created.location.is_empty() {
        return;
    }
    let session = world.read(cx).session.clone();
    crate::dialogs::launch::open(&session, &created.location, window, cx);
}

// ------------------------------------------------------------ Legacy actions

/// `copyCreatedInstance`.
fn copy_created(created: &Created, cx: &mut App) {
    if created.url.is_empty() {
        return;
    }
    copy_text(
        &created.url,
        t("dialog.world.success.instance_url_copied", cx),
        cx,
    );
}

/// `selfInviteCreatedInstance` / `openCreatedInstanceInGame`: one request
/// with `actionStatus` set.
fn legacy_request(this: &Entity<NewInstanceDialog>, created: Created, open: bool, cx: &mut App) {
    let (world, session) = {
        let d = this.read(cx);
        (d.world.clone(), d.session.clone())
    };
    if !is_concrete(&created.location) {
        let key = if open {
            "dialog.world.error.cannot_open_in_vrchat_location_is_not_a_concrete_instance"
        } else {
            "dialog.world.error.cannot_self_invite_location_is_not_a_concrete_instance"
        };
        toast(ToastKind::Error, t(key, cx), cx);
        return;
    }
    if !actions::begin(&world, "new-instance", cx) {
        return;
    }
    let Some(backend) = session.read(cx).backend.clone() else {
        actions::end(&world, cx);
        return;
    };
    cx.spawn(async move |cx| {
        let result = if open {
            open_in_game_request(&backend, &created, cx).await
        } else {
            let r = self_invite_request(&backend, &created).await;
            if r.is_ok() {
                cx.update(|cx| toast(ToastKind::Success, t("message.invite.self_sent", cx), cx));
            }
            r
        };
        cx.update(|cx| {
            actions::end(&world, cx);
            if let Err(message) = result {
                let key = if open {
                    "dialog.world.toast.failed_to_open_instance_in_vrchat"
                } else {
                    "dialog.world.toast.failed_to_send_self_invite"
                };
                let text = if message.trim().is_empty() {
                    t(key, cx).to_string()
                } else {
                    message
                };
                toast(ToastKind::Error, text, cx);
            }
        });
    })
    .detach();
}

/// `inviteCreatedInstance`: opens the invite dialog.
fn invite_created(
    this: &Entity<NewInstanceDialog>,
    created: &Created,
    window: &mut Window,
    cx: &mut App,
) {
    if created.location.is_empty() {
        return;
    }
    let (session, world_name) = {
        let d = this.read(cx);
        let name = super::s(d.world.read(cx).world.as_ref(), "name").to_string();
        (d.session.clone(), name)
    };
    let endpoint = session.read(cx).endpoint.clone();
    instance_invite::open(
        &session,
        InviteTarget {
            location: created.location.clone(),
            launch_token: created.token(),
            world_name: if world_name.is_empty() {
                created.location.clone()
            } else {
                world_name
            },
            endpoint,
        },
        window,
        cx,
    );
}

// ------------------------------------------------------------ View

/// A select-shaped trigger for the dropdown menus (group and the multiple
/// selects).
#[derive(IntoElement)]
struct FieldTrigger(SelectTrigger);

impl RenderOnce for FieldTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.0
    }
}

impl Expandable for FieldTrigger {
    fn expanded(self, _: bool) -> Self {
        self
    }
}

/// The `translate` callback of `option_translation`: the key's text, or an
/// empty string when the key has none.
fn translate_or_empty(cx: &App) -> impl Fn(&str) -> String + '_ {
    move |k| {
        let s = t(k, cx).to_string();
        if s == k {
            String::new()
        } else {
            s
        }
    }
}

/// A caption with its `used/limit` counter on the right.
fn counted_label(
    caption: SharedString,
    counter: String,
    muted: gpui::Hsla,
    cx: &App,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(label(caption, cx))
        .child(
            div()
                .text_size(px(text::XS))
                .text_color(muted)
                .child(counter),
        )
}

/// The first `width / 7` characters of `value`.
fn fit_text(value: &str, width: f32) -> String {
    let max = ((width - 40.) / 7.).max(8.) as usize;
    if value.chars().count() <= max {
        value.to_string()
    } else {
        format!(
            "{}…",
            value
                .chars()
                .take(max.saturating_sub(1))
                .collect::<String>()
        )
    }
}

const ACCESS_TYPES: [(&str, &str); 6] = [
    ("public", "dialog.new_instance.access_type_public"),
    ("friends+", "dialog.new_instance.access_type_friend_plus"),
    ("friends", "dialog.new_instance.access_type_friend"),
    ("invite+", "dialog.new_instance.access_type_invite_plus"),
    ("invite", "dialog.new_instance.access_type_invite"),
    ("group", "dialog.new_instance.access_type_group"),
];
const REGIONS: [(&str, &str); 4] = [
    ("US West", "dialog.new_instance.region_usw"),
    ("US East", "dialog.new_instance.region_use"),
    ("Europe", "dialog.new_instance.region_eu"),
    ("Japan", "dialog.new_instance.region_jp"),
];
const GROUP_ACCESS_TYPES: [(&str, &str); 3] = [
    ("public", "dialog.new_instance.group_access_type_public"),
    ("plus", "dialog.new_instance.group_access_type_plus"),
    ("members", "dialog.new_instance.group_access_type_members"),
];
const PERFORMANCE: [(&str, &str); 4] = [
    (
        "none",
        "dialog.new_instance.minimum_avatar_performance_none",
    ),
    (
        "Poor",
        "dialog.new_instance.minimum_avatar_performance_poor",
    ),
    (
        "Medium",
        "dialog.new_instance.minimum_avatar_performance_medium",
    ),
    (
        "Good",
        "dialog.new_instance.minimum_avatar_performance_good",
    ),
];

fn select_field(
    id: &'static str,
    caption: SharedString,
    choices: &[(&'static str, &'static str)],
    value: &str,
    width: f32,
    on_pick: impl Fn(&'static str, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let labels: Vec<SharedString> = choices.iter().map(|(_, k)| t(k, cx)).collect();
    let selected = choices.iter().position(|(v, _)| *v == value).unwrap_or(0);
    let values: Vec<&'static str> = choices.iter().map(|(v, _)| *v).collect();
    field()
        .child(label(caption, cx))
        .child(
            Select::new(id, labels, selected, width).on_change(move |i, window, cx| {
                if let Some(v) = values.get(i) {
                    on_pick(v, window, cx);
                }
            }),
        )
        .into_any_element()
}

/// `WorldNewInstanceMultiSelectField`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn multi_select(
    id: &'static str,
    caption: SharedString,
    placeholder: SharedString,
    description: Option<SharedString>,
    options: Vec<(String, String)>,
    value: Vec<String>,
    limit: usize,
    disabled: bool,
    width: f32,
    on_change: impl Fn(Vec<String>, &mut App) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    let p = theme(cx).palette().clone();
    let summary = if value.is_empty() {
        None
    } else {
        Some(
            value
                .iter()
                .map(|v| {
                    options
                        .iter()
                        .find(|(o, _)| o == v)
                        .map(|(_, l)| l.clone())
                        .unwrap_or_else(|| v.clone())
                })
                .collect::<Vec<_>>()
                .join(", "),
        )
    };
    let full = value.len() >= limit;
    let mut trigger = SelectTrigger::new(
        (gpui::ElementId::from(id), "trigger"),
        fit_text(summary.as_deref().unwrap_or(&placeholder), width),
        width,
    );
    if summary.is_none() {
        trigger = trigger.text_color(p.get("muted-foreground"));
    }
    let entries: Vec<MenuEntry> = options
        .iter()
        .map(|(key, text)| {
            let on = value.contains(key);
            let (key, current, on_change) = (key.clone(), value.clone(), on_change.clone());
            MenuItem::new(text.clone())
                .checked(on)
                .disabled(full && !on)
                .keep_open()
                .on_select(move |_, cx| {
                    let mut next = current.clone();
                    if let Some(pos) = next.iter().position(|v| *v == key) {
                        next.remove(pos);
                    } else {
                        next.push(key.clone());
                    }
                    next.truncate(limit);
                    on_change(next, cx);
                })
                .into()
        })
        .collect();
    let menu = DropdownMenu::new((gpui::ElementId::from(id), "menu"), FieldTrigger(trigger))
        .entries(entries)
        .align(Align::Start)
        .width(width.max(224.))
        .max_height(288.);
    field()
        .child(counted_label(
            caption,
            format!("{}/{limit}", value.len()),
            p.get("muted-foreground"),
            cx,
        ))
        .child(if disabled {
            div().opacity(0.5).child(menu).into_any_element()
        } else {
            menu.into_any_element()
        })
        .children(description.map(|d| field_description(d, cx)))
        .into_any_element()
}

impl NewInstanceDialog {
    /// `renderGroupPicker`. The Normal tab lists only the groups we can
    /// create an instance in (`normalGroupOptions`), the Legacy tab all of
    /// them; the chosen group is listed either way.
    fn group_picker(
        &self,
        this: &Entity<Self>,
        id: &'static str,
        creatable_only: bool,
        width: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        // No groups to pick from: the id is typed. `group_id` follows every
        // keystroke, so it must not turn the field into a select.
        if self.groups.is_empty() {
            return text_input(&self.group_input, Some(width), false, window, cx)
                .into_any_element();
        }
        let p = theme(cx).palette().clone();
        let mut options: Vec<GroupOption> = self
            .groups
            .iter()
            .filter(|g| !creatable_only || is_instance_creatable_group(g))
            .cloned()
            .collect();
        if !self.form.group_id.is_empty() && !options.iter().any(|g| g.id == self.form.group_id) {
            // `currentGroupOption`.
            let current = self
                .selected_group()
                .cloned()
                .unwrap_or_else(|| GroupOption {
                    id: self.form.group_id.clone(),
                    name: if self.form.group_name.is_empty() {
                        self.form.group_id.clone()
                    } else {
                        self.form.group_name.clone()
                    },
                    ..GroupOption::default()
                });
            options.insert(0, current);
        }
        let current = options.iter().find(|g| g.id == self.form.group_id);
        let mut trigger = SelectTrigger::new(
            (gpui::ElementId::from(id), "trigger"),
            fit_text(
                &current
                    .map(group_label)
                    .unwrap_or_else(|| t("dialog.new_instance.group_placeholder", cx).to_string()),
                width,
            ),
            width,
        );
        if current.is_none() {
            trigger = trigger.text_color(p.get("muted-foreground"));
        }
        let entries: Vec<MenuEntry> = options
            .iter()
            .map(|g| {
                let (this, gid) = (this.clone(), g.id.clone());
                MenuItem::new(group_label(g))
                    .checked(g.id == self.form.group_id)
                    .on_select(move |window, cx| {
                        this.update(cx, |d, cx| d.pick_group(&gid, window, cx))
                    })
                    .into()
            })
            .collect();
        DropdownMenu::new((gpui::ElementId::from(id), "menu"), FieldTrigger(trigger))
            .entries(entries)
            .align(Align::Start)
            .width(width.max(224.))
            .max_height(288.)
            .into_any_element()
    }

    fn checkbox(
        &self,
        id: &'static str,
        caption: SharedString,
        checked: bool,
        on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
        disabled: bool,
        cx: &App,
    ) -> AnyElement {
        field_row()
            .child(
                Checkbox::new(id, checked)
                    .disabled(disabled)
                    .on_change(on_change),
            )
            .child(label(caption, cx))
            .into_any_element()
    }

    /// The access segmented control (`TabsList`, six columns from `@xl`,
    /// else three).
    fn access_control(
        &self,
        this: &Entity<Self>,
        width: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let th = theme(cx);
        let p = th.palette().clone();
        let active_bg = p.get(if th.is_dark() { "input" } else { "background" });
        let columns = if width >= 576. { 6 } else { 3 };
        let mut items: Vec<AnyElement> = Vec::new();
        for (i, (value, key)) in ACCESS_TYPES.into_iter().enumerate() {
            let active = self.form.access_type == value;
            let pick = {
                let this = this.clone();
                move |cx: &mut App| {
                    this.update(cx, |d, cx| {
                        d.form.access_type = value.to_string();
                        d.changed(cx);
                    })
                }
            };
            let activate: Activate = {
                let pick = pick.clone();
                std::rc::Rc::new(move |_, cx| pick(cx))
            };
            let focus = window
                .use_keyed_state(("new-instance-access-focus", i), cx, |_, cx| {
                    cx.focus_handle().tab_stop(true)
                })
                .read(cx)
                .clone();
            let hover_fg = p.get("muted-foreground");
            let mut item = div()
                .id(("new-instance-access", i))
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_center()
                .h(px(30.))
                .px(px(9.))
                .rounded(radius_md())
                .border_1()
                .border_color(gpui::transparent_black())
                .text_size(px(text::SM))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .child(div().min_w_0().truncate().child(t(key, cx)))
                .on_click(move |_, _, cx| pick(cx));
            item = if active {
                item.bg(active_bg).text_color(p.get("foreground"))
            } else {
                item.text_color(p.get("muted-foreground/72"))
                    .hover(move |s| s.text_color(hover_fg))
            };
            let item = tab_stop_with(
                item,
                focus,
                Ring::Inset(p.get("ring")),
                radius_md(),
                Some(activate),
                window,
            );
            items.push(item.into_any_element());
        }
        let mut rows = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(2.))
            .rounded(radius_lg())
            .bg(p.get("state-pressed-surface"));
        let mut items = items.into_iter().peekable();
        while items.peek().is_some() {
            let row: Vec<AnyElement> = items.by_ref().take(columns).collect();
            rows = rows.child(div().flex().gap(px(2.)).children(row));
        }
        rows.into_any_element()
    }

    /// The bordered group options, shown for group access.
    fn group_box(
        &self,
        this: &Entity<Self>,
        inner: f32,
        wide: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let f = &self.form;
        // The box's padding and border.
        let content = inner - 34.;
        let col = if wide { (content - 24.) / 2. } else { content };
        let cell = |el: AnyElement| div().w(px(col)).child(el).into_any_element();

        let access_labels: Vec<SharedString> =
            GROUP_ACCESS_TYPES.iter().map(|(_, k)| t(k, cx)).collect();
        let access_selected = GROUP_ACCESS_TYPES
            .iter()
            .position(|(v, _)| *v == f.group_access_type)
            .unwrap_or(0);
        let selected_group = self.selected_group();
        let forbidden: Vec<usize> = GROUP_ACCESS_TYPES
            .iter()
            .enumerate()
            .filter(|(_, (v, _))| !can_create_group_instance(selected_group, v))
            .map(|(i, _)| i)
            .collect();
        let group_access = {
            let this = this.clone();
            field()
                .child(label(t("dialog.new_instance.group_access_type", cx), cx))
                .child(
                    Select::new(
                        "new-instance-group-access",
                        access_labels,
                        access_selected,
                        col,
                    )
                    .disabled_options(forbidden)
                    .on_change(move |i, _, cx| {
                        if let Some((v, _)) = GROUP_ACCESS_TYPES.get(i) {
                            this.update(cx, |d, cx| {
                                d.form.group_access_type = v.to_string();
                                d.changed(cx);
                            })
                        }
                    }),
                )
                .into_any_element()
        };
        let performance = {
            let this = this.clone();
            select_field(
                "new-instance-performance",
                t("dialog.new_instance.minimum_avatar_performance", cx),
                &PERFORMANCE,
                if f.minimum_avatar_performance.is_empty() {
                    "none"
                } else {
                    &f.minimum_avatar_performance
                },
                col,
                move |v, _, cx| {
                    this.update(cx, |d, cx| {
                        d.form.minimum_avatar_performance =
                            normalize_minimum_avatar_performance(if v == "none" { "" } else { v })
                                .to_string();
                        d.changed(cx);
                    })
                },
                cx,
            )
        };

        let mut cells: Vec<AnyElement> = vec![
            cell(
                field()
                    .child(label(t("dialog.new_instance.group_id", cx), cx))
                    .child(self.group_picker(this, "new-instance-group", true, col, window, cx))
                    .into_any_element(),
            ),
            cell(group_access),
            cell(performance),
        ];
        if f.group_access_type == "members" {
            cells.push(cell(
                field()
                    .child(label(t("dialog.world.label.role_ids", cx), cx))
                    .child(text_input(&self.role_ids, Some(col), false, window, cx))
                    .into_any_element(),
            ));
        }
        let queue = self.checkbox(
            "new-instance-queue",
            t("dialog.world.label.queue_enabled", cx),
            f.queue_enabled,
            {
                let this = this.clone();
                move |on, _, cx| {
                    this.update(cx, |d, cx| {
                        d.form.queue_enabled = on;
                        d.changed(cx);
                    })
                }
            },
            false,
            cx,
        );
        let age_gate = self.checkbox(
            "new-instance-age-gate",
            t("dialog.world.label.age_gate", cx),
            f.age_gate,
            {
                let this = this.clone();
                move |on, _, cx| {
                    this.update(cx, |d, cx| {
                        d.form.age_gate = on;
                        d.changed(cx);
                    })
                }
            },
            false,
            cx,
        );
        cells.push(
            div()
                .w(px(content))
                .flex()
                .flex_wrap()
                .gap_x(px(24.))
                .gap_y(px(8.))
                .child(queue)
                .child(age_gate)
                .into_any_element(),
        );
        div()
            .flex()
            .flex_wrap()
            .gap_x(px(24.))
            .gap_y(px(16.))
            .p(px(16.))
            .rounded(radius_lg())
            .border_1()
            .border_color(p.get("border"))
            .children(cells)
            .into_any_element()
    }

    /// The collapsed Instance Details: description, category, languages and
    /// vibes behind a one-line summary.
    fn details_section(
        &self,
        this: &Entity<Self>,
        inner: f32,
        wide: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let submitting = self.submitting(cx);
        let f = &self.form;
        let col = if wide { (inner - 24.) / 2. } else { inner };
        let lang_items = language_items(self.config.as_ref(), &f.languages);
        let vibe_items: Vec<(String, String)> = self
            .options
            .as_ref()
            .map(|o| {
                o.vibes
                    .iter()
                    .map(|(id, name)| {
                        (
                            id.clone(),
                            option_label(name, OptionKind::Vibe, translate_or_empty(cx)),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let label_of = |items: &[(String, String)], key: &String| {
            items
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, l)| l.clone())
                .unwrap_or_else(|| key.clone())
        };
        let summary = details_summary(
            self.options.as_ref().and_then(|o| {
                o.categories
                    .iter()
                    .find(|(id, _)| *id == f.category_id)
                    .map(|(_, name)| {
                        option_label(name, OptionKind::Category, translate_or_empty(cx))
                    })
            }),
            f.languages
                .iter()
                .map(|k| label_of(&lang_items, k))
                .collect(),
            f.vibe_ids
                .iter()
                .map(|id| label_of(&vibe_items, id))
                .collect(),
            &f.description,
        );
        let summary: SharedString = if summary.is_empty() {
            t("dialog.new_instance.details_empty", cx)
        } else {
            summary.into()
        };

        let open = self.details_open;
        let toggle = {
            let this = this.clone();
            move |cx: &mut App| {
                this.update(cx, |d, cx| {
                    d.details_open = !d.details_open;
                    cx.notify();
                })
            }
        };
        let activate: Activate = {
            let toggle = toggle.clone();
            std::rc::Rc::new(move |_, cx| toggle(cx))
        };
        let focus = window
            .use_keyed_state("new-instance-details-focus", cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let hover_bg = p.get("state-hover-surface");
        let trigger = div()
            .id("new-instance-details")
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(8.))
            .rounded(radius_lg())
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .child(
                icon(
                    if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    16.,
                    p.get("muted-foreground"),
                )
                .flex_none(),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(text::SM))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t("dialog.new_instance.details", cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(text::XS))
                    .text_color(p.get("muted-foreground"))
                    .child(summary),
            )
            .on_click(move |_, _, cx| toggle(cx));
        let trigger = tab_stop_with(
            trigger,
            focus,
            Ring::Inset(p.get("ring")),
            radius_lg(),
            Some(activate),
            window,
        );
        let section = div()
            .flex()
            .flex_col()
            .min_w_0()
            .pt(px(8.))
            .border_t_1()
            .border_color(p.get("border"))
            .child(trigger);
        if !open {
            return section.into_any_element();
        }

        let description = field()
            .child(counted_label(
                t("dialog.new_instance.description", cx),
                format!("{}/{DESCRIPTION_MAX}", f.description.chars().count()),
                p.get("muted-foreground"),
                cx,
            ))
            .child(text_area(&self.description, window, cx))
            .into_any_element();

        let categories = self
            .options
            .as_ref()
            .filter(|o| !o.categories.is_empty())
            .map(|o| {
                let chips: Vec<AnyElement> = o
                    .categories
                    .iter()
                    .enumerate()
                    .map(|(i, (id, name))| {
                        let (this, id) = (this.clone(), id.clone());
                        let tip =
                            option_translation(name, OptionKind::Category, translate_or_empty(cx));
                        let on = f.category_id == id;
                        let button = Button::new(("new-instance-category", i), name.clone())
                            .variant(if on {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Outline
                            })
                            .size(ButtonSize::Sm)
                            .disabled(submitting)
                            .title(tip)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |d, cx| {
                                    d.form.category_id = id.clone();
                                    d.changed(cx);
                                })
                            });
                        button.into_any_element()
                    })
                    .collect();
                field()
                    .child(label(t("dialog.new_instance.category", cx), cx))
                    .child(div().flex().flex_wrap().gap(px(6.)).children(chips))
                    .into_any_element()
            });

        let languages = multi_select(
            "new-instance-languages",
            t("dialog.user.label.languages", cx),
            t("dialog.user.action.select_language", cx),
            self.config.is_none().then(|| {
                t(
                    "dialog.user.label.vrchat_language_list_unavailable_using_local_language_codes",
                    cx,
                )
            }),
            lang_items,
            f.languages.clone(),
            LANGUAGE_LIMIT,
            submitting,
            col,
            {
                let this = this.clone();
                move |next, cx| {
                    this.update(cx, |d, cx| {
                        d.form.languages = next;
                        d.changed(cx);
                    })
                }
            },
            cx,
        );
        let vibes = self.options.as_ref().map(|_| {
            multi_select(
                "new-instance-vibes",
                t("dialog.new_instance.vibes", cx),
                t("dialog.new_instance.vibes_placeholder", cx),
                Some(t("dialog.new_instance.vibes_hint", cx)),
                vibe_items,
                f.vibe_ids.clone(),
                VIBE_LIMIT,
                submitting,
                col,
                {
                    let this = this.clone();
                    move |next, cx| {
                        this.update(cx, |d, cx| {
                            d.form.vibe_ids = next;
                            d.changed(cx);
                        })
                    }
                },
                cx,
            )
        });
        let cell = |el: AnyElement| div().w(px(col)).child(el).into_any_element();

        section
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .pt(px(8.))
                    .child(description)
                    .children(categories)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_x(px(24.))
                            .gap_y(px(16.))
                            .child(cell(languages))
                            .children(vibes.map(cell)),
                    ),
            )
            .into_any_element()
    }

    /// The Normal tab: access, the group options, the name and region, then
    /// the collapsed details.
    fn normal_tab(
        &self,
        this: &Entity<Self>,
        inner: f32,
        wide: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let submitting = self.submitting(cx);
        let f = &self.form;
        // `sm:grid-cols-[minmax(0,1fr)_14rem]`.
        let (name_width, region_width) = if wide {
            (inner - 24. - 224., 224.)
        } else {
            (inner, inner)
        };

        let access = field()
            .child(label(t("dialog.world.label.access", cx), cx))
            .child(self.access_control(this, inner, window, cx))
            .into_any_element();
        let group =
            (f.access_type == "group").then(|| self.group_box(this, inner, wide, window, cx));

        // The instance name with its presets.
        let presets = &f.display_name_presets;
        let name_input = {
            let mut input =
                text_input(&self.display_name, Some(name_width), submitting, window, cx);
            if !presets.is_empty() {
                let entries: Vec<MenuEntry> = presets
                    .iter()
                    .map(|name| {
                        let (this, name) = (this.clone(), name.clone());
                        MenuItem::new(name.clone())
                            .on_select(move |window, cx| {
                                this.update(cx, |d, cx| {
                                    // `selectDisplayNamePreset`.
                                    d.form.display_name_presets = prepend_display_name_preset(
                                        &d.form.display_name_presets,
                                        &name,
                                    );
                                    d.form.display_name = name.clone();
                                    d.display_name
                                        .update(cx, |s, cx| s.set_value(name.clone(), window, cx));
                                    save_preset(&d.session, name.clone(), cx);
                                    d.changed(cx);
                                })
                            })
                            .into()
                    })
                    .collect();
                input = input.suffix(
                    DropdownMenu::new(
                        "new-instance-presets",
                        Button::new("new-instance-presets-trigger", "")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconXs)
                            .icon("chevron-down"),
                    )
                    .entries(entries)
                    .align(Align::Start)
                    .width(320.)
                    .max_height(256.),
                );
            }
            input
        };
        let name_field = field()
            .child(label(t("dialog.new_instance.display_name", cx), cx))
            .child(name_input)
            .into_any_element();

        let region = {
            let this = this.clone();
            select_field(
                "new-instance-region",
                t("dialog.new_instance.region", cx),
                &REGIONS,
                &f.region,
                region_width,
                move |v, _, cx| {
                    this.update(cx, |d, cx| {
                        d.form.region = v.to_string();
                        d.changed(cx);
                    })
                },
                cx,
            )
        };

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(access)
            .children(group)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(24.))
                    .gap_y(px(16.))
                    .child(div().w(px(name_width)).child(name_field))
                    .child(div().w(px(region_width)).child(region)),
            )
            .child(self.details_section(this, inner, wide, window, cx))
            .into_any_element()
    }

    /// The Legacy tab and the computed instance under it.
    fn legacy_tab(
        &self,
        this: &Entity<Self>,
        width: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let f = &self.form;
        let patch = |apply: fn(&mut Form, &str)| {
            let this = this.clone();
            move |v: &'static str, _: &mut Window, cx: &mut App| {
                this.update(cx, |d, cx| {
                    apply(&mut d.form, v);
                    d.changed(cx);
                })
            }
        };
        let mut col: Vec<AnyElement> = vec![
            select_field(
                "legacy-access",
                t("dialog.world.label.access", cx),
                &ACCESS_TYPES,
                &f.access_type,
                width,
                patch(|f, v| f.access_type = v.to_string()),
                cx,
            ),
            select_field(
                "legacy-region",
                t("dialog.new_instance.region", cx),
                &REGIONS,
                &f.region,
                width,
                patch(|f, v| f.region = v.to_string()),
                cx,
            ),
            field()
                .child(label(t("table.previous_instances.instance_name", cx), cx))
                .child(text_input(
                    &self.instance_name,
                    Some(width),
                    false,
                    window,
                    cx,
                ))
                .into_any_element(),
        ];
        if f.access_type != "public" && f.access_type != "group" {
            col.push(
                field()
                    .child(label(t("dialog.world.label.user_id", cx), cx))
                    .child(text_input(
                        &self.legacy_user,
                        Some(width),
                        false,
                        window,
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        if f.access_type == "group" {
            col.push(
                field()
                    .child(label(t("dialog.new_instance.group_id", cx), cx))
                    .child(self.group_picker(this, "legacy-group", false, width, window, cx))
                    .into_any_element(),
            );
            col.push(select_field(
                "legacy-group-access",
                t("dialog.new_instance.group_access_type", cx),
                &GROUP_ACCESS_TYPES,
                &f.group_access_type,
                width,
                patch(|f, v| f.group_access_type = v.to_string()),
                cx,
            ));
            col.push(self.checkbox(
                "legacy-age-gate",
                t("dialog.world.label.age_gate", cx),
                f.age_gate,
                {
                    let this = this.clone();
                    move |on, _, cx| {
                        this.update(cx, |d, cx| {
                            d.form.age_gate = on;
                            d.changed(cx);
                        })
                    }
                },
                false,
                cx,
            ));
        }
        if f.access_type == "invite" || f.access_type == "friends" {
            col.push(self.checkbox(
                "legacy-strict",
                t("dialog.world.label.strict", cx),
                f.strict,
                {
                    let this = this.clone();
                    move |on, _, cx| {
                        this.update(cx, |d, cx| {
                            d.form.strict = on;
                            d.changed(cx);
                        })
                    }
                },
                false,
                cx,
            ));
        }
        let readonly = |caption: SharedString, value: String, cx: &App| {
            field()
                .child(label(caption, cx))
                .child(
                    div()
                        .w(px(width))
                        .h(px(32.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .overflow_hidden()
                        .rounded(radius_lg())
                        .border_1()
                        .border_color(p.get("input"))
                        .text_size(px(text::SM))
                        .whitespace_nowrap()
                        .child(value),
                )
                .into_any_element()
        };
        let created = self.legacy_created();
        let mut out = div().flex().flex_col().gap(px(16.)).children(col);
        if let Some(created) = created {
            out = out
                .child(readonly(
                    t("dialog.world.label.location", cx),
                    created.location.clone(),
                    cx,
                ))
                .child(readonly(t("dialog.new_instance.url", cx), created.url, cx));
        }
        out.into_any_element()
    }
}

impl Render for NewInstanceDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let p = theme(cx).palette().clone();
        let viewport = css_size(window.viewport_size());
        let vw = f32::from(viewport.width);
        let dialog = dialog_width(viewport);
        // The padding and border of the dialog surface.
        let inner = dialog - 34.;
        let wide = vw >= 640.;

        let title_key = match self.after {
            AfterCreate::OpenInGame => "dialog.world.actions.new_instance_and_open_ingame",
            AfterCreate::SelfInvite => "dialog.world.actions.new_instance_and_self_invite",
            AfterCreate::None => "dialog.new_instance.header",
        };
        let subtitle = if self.world_name.is_empty() {
            t("dialog.world.label.world", cx).to_string()
        } else {
            self.world_name.clone()
        };
        let tabs = Tabs::new(
            "new-instance-tabs",
            [
                t("dialog.new_instance.normal", cx),
                t("dialog.new_instance.legacy", cx),
            ],
        )
        .selected(usize::from(self.form.legacy))
        .on_select({
            let this = this.clone();
            move |i, _, cx| this.update(cx, |d, cx| d.set_tab(i == 1, cx))
        });
        let body = if self.form.legacy {
            self.legacy_tab(&this, inner, window, cx)
        } else {
            self.normal_tab(&this, inner, wide, window, cx)
        };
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
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t(title_key, cx)),
                    )
                    .child(field_description(subtitle, cx)),
            )
            .child(tabs)
            .child(body)
            .child(div().h(px(0.)).border_color(p.get("border")))
    }
}

/// `DialogFooter`.
fn footer_bar(dialog: &Entity<NewInstanceDialog>, cx: &App) -> AnyElement {
    let (legacy, blocked, submitting, game_running, self_invite_label, created, user_id) = {
        let d = dialog.read(cx);
        (
            d.form.legacy,
            d.create_blocked(),
            d.submitting(cx),
            d.session.read(cx).game_running,
            d.after == AfterCreate::SelfInvite,
            d.legacy_created(),
            d.user_id.clone(),
        )
    };
    let row = band(cx).flex_wrap().justify_end();
    if let Some(created) = created {
        let invite_disabled = (created.access_type == "friends" || created.access_type == "invite")
            && !created.owner_id.is_empty()
            && !user_id.is_empty()
            && created.owner_id != user_id;
        let button = |id: &'static str, caption: SharedString| {
            Button::new(id, caption)
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .disabled(submitting)
        };
        let (d_self, d_invite, d_launch, d_open) = (
            dialog.clone(),
            dialog.clone(),
            dialog.clone(),
            dialog.clone(),
        );
        let (c_copy, c_self, c_invite, c_launch, c_open) = (
            created.clone(),
            created.clone(),
            created.clone(),
            created.clone(),
            created,
        );
        return row
            .child(
                button("legacy-copy", t("dialog.world.info.copy_url", cx))
                    .on_click(move |_, _, cx| copy_created(&c_copy, cx)),
            )
            .child(
                button(
                    "legacy-self-invite",
                    t("dialog.world.label.self_invite", cx),
                )
                .on_click(move |_, _, cx| legacy_request(&d_self, c_self.clone(), false, cx)),
            )
            .child(
                button("legacy-invite", t("dialog.world.action.invite", cx))
                    .disabled(submitting || invite_disabled)
                    .on_click(move |_, window, cx| {
                        invite_created(&d_invite, &c_invite, window, cx)
                    }),
            )
            .child(
                button("legacy-launch", t("dialog.world.action.launch", cx))
                    .variant(if game_running {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Default
                    })
                    .on_click(move |_, window, cx| {
                        let world = d_launch.read(cx).world.clone();
                        launch_created(&world, &c_launch, window, cx)
                    }),
            )
            .children(game_running.then(|| {
                button("legacy-open", t("dialog.world.action.open_in_game", cx))
                    .variant(ButtonVariant::Default)
                    .on_click(move |_, _, cx| legacy_request(&d_open, c_open.clone(), true, cx))
            }))
            .into_any_element();
    }
    let (reset, submit) = (dialog.clone(), dialog.clone());
    row.when(!legacy, |el| {
        el.child(
            div().mr_auto().child(
                Button::new(
                    "new-instance-reset",
                    t("dialog.new_instance.reset_defaults", cx),
                )
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Sm)
                .icon("rotate-ccw")
                .disabled(submitting)
                .on_click(move |_, window, cx| reset.update(cx, |d, cx| d.reset(window, cx))),
            ),
        )
    })
    .child(
        Button::new("new-instance-cancel", t("common.actions.cancel", cx))
            .variant(ButtonVariant::Outline)
            .size(ButtonSize::Sm)
            .disabled(submitting)
            .on_click(|_, window, cx| host::close(DIALOG, window, cx)),
    )
    .child(
        Button::new(
            "new-instance-create",
            if self_invite_label {
                t("dialog.new_instance.create_and_invite", cx)
            } else {
                t("dialog.new_instance.create_instance", cx)
            },
        )
        .size(ButtonSize::Sm)
        .loading(submitting)
        .disabled(submitting || legacy || blocked)
        .on_click(move |_, window, cx| submit.update(cx, |d, cx| d.submit(window, cx))),
    )
    .into_any_element()
}
