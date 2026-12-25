//! `UserDialogProfileEditPanel` (`openSelfProfileEditor`): your own profile
//! editor. Tabs: Details (spoken languages, pronouns, bio links, bio), Profile
//! Icon and Banner ([`media`]), Icon Frame, Profile Effect and Nameplate
//! Effect ([`decorations`]) and Background ([`background`]).
//!
//! The details save through `saveSelfProfileDetails`: the bio and links in one
//! profile update, the pronouns in a user update, then the language tags.
//! Nothing is sent until a button or tile is clicked; the editor reads your
//! own appearance profile once when it opens. The details wait for it: the
//! signed-in user's record has no bio or links, and saving over ones that
//! were never read would delete them.

mod background;
mod colors;
mod decorations;
mod media;
mod model;
mod service;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Window};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use serde_json::{json, Value};
use vrcx_0_application::social::{
    VrchatCurrentUserProfileUpdateInput, VrchatCurrentUserTagsInput, VrchatCurrentUserUpdateInput,
};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Tabs};
use vrcx_0_native_kit::forms::{field, label};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, text_area, textarea_state, TextInput};
use vrcx_0_native_kit::layout::{EmptyVariant, ScrollArea};
use vrcx_0_native_kit::overlay::hint_tooltip;
use vrcx_0_native_kit::page::{
    empty_state, loading_state, page_back_button, page_title, page_toolbar,
};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{text, theme};

use super::parts;
use crate::dialogs::host::{self, DialogSpec};
use crate::dialogs::social_status::STATUS_OPTIONS;
use crate::dialogs::world::{language_items, multi_select};
use crate::entity::actions::toast;
use crate::entity::format::{js_length, over_limit};
use crate::entity::AppSession;
use crate::gallery::model::ProfileField;
use crate::session::Session;
use decorations::{slot_picker, Decorations};
use model::{
    language_changes, normalize_language_keys, normalize_links, read_details, Details, Tab,
    BIO_MAX, LIST_LIMIT, PRONOUNS_MAX, TABS,
};

const DIALOG_ID: &str = "user-profile-edit";
const DIALOG_WIDTH: f32 = 640.;

/// The writes of a details save that went through.
#[derive(Default)]
struct Applied {
    profile: bool,
    user: bool,
    removed: Vec<String>,
    added: Vec<String>,
}

impl Applied {
    /// Moves the written parts of `original` to what was sent; `languages`
    /// are the current user's after the tag writes.
    fn rebase(&self, original: &mut Details, draft: &Details, languages: Vec<String>) {
        if self.profile {
            original.bio = draft.bio.clone();
            original.bio_links = draft.bio_links.clone();
        }
        if self.user {
            original.pronouns = draft.pronouns.clone();
        }
        if !self.added.is_empty() || !self.removed.is_empty() {
            original.languages = languages;
        }
    }
}

/// Whether the details were read from the profile endpoint.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Loading,
    Ready,
    Failed,
}

fn dialog_height(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    (f32::from(viewport.height) * 0.85).min(720.)
}

pub struct ProfileEditDialog {
    session: Entity<Session>,
    decorations: Entity<Decorations>,
    background: Entity<background::BackgroundPicker>,
    media: Option<Entity<media::MediaPicker>>,
    tab: usize,
    bio: Entity<TextareaState>,
    pronouns: Entity<InputState>,
    links: Vec<Entity<InputState>>,
    languages: Vec<String>,
    /// `useVrchatConfigStore`'s config, for the language options.
    config: Option<Value>,
    original: Details,
    load: Load,
    saving: bool,
}

impl ProfileEditDialog {
    fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let original = read_details(&session.read(cx).current_user);
        let bio = textarea_state(&t("dialog.bio.bio_placeholder", cx), window, cx);
        bio.update(cx, |s, cx| s.set_value(original.bio.clone(), window, cx));
        cx.observe(&bio, |_, _, cx| cx.notify()).detach();
        // `maxLength={512}` and `value.slice(0, 512)`.
        cx.subscribe_in(&bio, window, |_, bio, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(cut) = over_limit(bio.read(cx).value().as_ref(), BIO_MAX) {
                    bio.update(cx, |s, cx| s.set_value(cut, window, cx));
                }
            }
        })
        .detach();
        let pronouns = input_state(
            &t("dialog.pronouns.pronouns_placeholder", cx),
            &original.pronouns,
            window,
            cx,
        );
        cx.observe(&pronouns, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(
            &pronouns,
            window,
            |_, pronouns, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Some(cut) = over_limit(pronouns.read(cx).value().as_ref(), PRONOUNS_MAX)
                    {
                        pronouns.update(cx, |s, cx| s.set_value(cut, window, cx));
                    }
                }
            },
        )
        .detach();
        let links = Self::link_states(&original, window, cx);
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        let decorations = {
            let session = session.clone();
            cx.new(|cx| Decorations::new(session, cx))
        };
        let background = background::background_picker(&session, &decorations, window, cx);
        let mut this = Self {
            languages: original.languages.clone(),
            session,
            decorations,
            background,
            media: None,
            tab: 0,
            bio,
            pronouns,
            links,
            config: None,
            original,
            load: Load::Loading,
            saving: false,
        };
        this.load_config(cx);
        this.load_profile(window, cx);
        this
    }

    /// Reads your own profile and fills the details from it.
    fn load_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, user_id) = {
            let s = self.session.read(cx);
            (s.backend.clone(), s.user_id.to_string())
        };
        if backend.is_none() || user_id.is_empty() {
            self.load = Load::Ready;
            return;
        }
        self.load = Load::Loading;
        cx.notify();
        let session = self.session.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = service::fetch_appearance(backend, user_id.clone()).await;
            let _ = cx.update(|window, cx| {
                // Another account can have signed in meanwhile.
                let current = session.read(cx).user_id.as_ref() == user_id;
                let appearance = result.ok().filter(|a| a.is_object() && current);
                if let Some(appearance) = &appearance {
                    session.update(cx, |s, cx| {
                        service::merge_appearance(&mut s.current_user, appearance);
                        cx.notify();
                    });
                }
                let _ = this.update(cx, |d, cx| {
                    if appearance.is_some() {
                        d.load = Load::Ready;
                        d.original = read_details(&d.session.read(cx).current_user);
                        d.reset_draft(window, cx);
                    } else {
                        d.load = Load::Failed;
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    /// One input per saved link, and at least one empty input.
    fn link_states(
        details: &Details,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Entity<InputState>> {
        (0..details.bio_links.len().max(1))
            .map(|i| {
                let value = details.bio_links.get(i).map(String::as_str).unwrap_or("");
                Self::link_state(i, value, window, cx)
            })
            .collect()
    }

    fn link_state(
        index: usize,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let state = input_state(
            &format!("https://example.com/{}", index + 1),
            value,
            window,
            cx,
        );
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        state
    }

    /// The spoken language options.
    fn load_config(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.session.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let config = backend
                .call_async(|h| async move {
                    let response = h.vrchat_config().get().await.ok()?;
                    serde_json::from_str::<Value>(&response.data).ok()
                })
                .await
                .flatten();
            let _ = this.update(cx, |d, cx| {
                d.config = config;
                cx.notify();
            });
        })
        .detach();
    }

    fn select_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= TABS.len() || index == self.tab {
            return;
        }
        self.tab = index;
        self.media = match TABS[index] {
            Tab::UserIcon => Some(media::media_picker(
                &self.session,
                ProfileField::UserIcon,
                window,
                cx,
            )),
            Tab::Banner => Some(media::media_picker(
                &self.session,
                ProfileField::Banner,
                window,
                cx,
            )),
            _ => None,
        };
        cx.notify();
    }

    fn draft(&self, cx: &App) -> Details {
        let values: Vec<String> = self
            .links
            .iter()
            .map(|l| l.read(cx).value().to_string())
            .collect();
        Details {
            bio: self.bio.read(cx).value().to_string(),
            bio_links: normalize_links(values.iter().map(String::as_str)),
            pronouns: self.pronouns.read(cx).value().to_string(),
            languages: normalize_language_keys(&self.languages),
        }
    }

    /// `resetSelfProfileDetailsDraft`.
    fn reset_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let original = self.original.clone();
        self.bio
            .update(cx, |s, cx| s.set_value(original.bio.clone(), window, cx));
        self.pronouns.update(cx, |s, cx| {
            s.set_value(original.pronouns.clone(), window, cx)
        });
        self.links = Self::link_states(&original, window, cx);
        self.languages = original.languages;
        cx.notify();
    }

    fn add_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.links.len() >= LIST_LIMIT {
            return;
        }
        let state = Self::link_state(self.links.len(), "", window, cx);
        self.links.push(state);
        cx.notify();
    }

    fn remove_link(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.links.len() <= 1 {
            if let Some(state) = self.links.first() {
                state.update(cx, |s, cx| s.set_value("", window, cx));
            }
        } else if index < self.links.len() {
            self.links.remove(index);
        }
        cx.notify();
    }

    /// `saveSelfProfileDetails`.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.load != Load::Ready {
            return;
        }
        let draft = self.draft(cx);
        let mut profile_patch = serde_json::Map::new();
        let mut user_patch = serde_json::Map::new();
        if draft.bio != self.original.bio {
            profile_patch.insert("bio".into(), json!(draft.bio));
        }
        if draft.bio_links != self.original.bio_links {
            profile_patch.insert("bioLinks".into(), json!(draft.bio_links));
        }
        if draft.pronouns != self.original.pronouns {
            user_patch.insert("pronouns".into(), json!(draft.pronouns));
        }
        let (add, remove) = language_changes(&self.original.languages, &draft.languages);
        if profile_patch.is_empty() && user_patch.is_empty() && add.is_empty() && remove.is_empty()
        {
            host::close(DIALOG_ID, window, cx);
            return;
        }
        self.saving = true;
        // The result is reported from here; closing now would hide it.
        host::set_busy(DIALOG_ID, true, cx);
        cx.notify();
        let backend = self.session.read(cx).backend.clone();
        let (has_profile, has_user) = (!profile_patch.is_empty(), !user_patch.is_empty());
        let (profile, user) = (Value::Object(profile_patch), Value::Object(user_patch));
        let session = self.session.clone();
        let (add_tags, remove_tags): (Vec<String>, Vec<String>) = (
            add.iter().map(|k| format!("language_{k}")).collect(),
            remove.iter().map(|k| format!("language_{k}")).collect(),
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = parts::call(backend, move |h| async move {
                // What went through, also when a later write fails.
                let mut applied = Applied::default();
                let outcome: Result<(), String> = async {
                    if has_profile {
                        let input: VrchatCurrentUserProfileUpdateInput =
                            serde_json::from_value(json!({ "params": profile }))
                                .map_err(|e| e.to_string())?;
                        let response = h
                            .current_user_mutations()
                            .update_profile(input)
                            .await
                            .map_err(|e| e.to_string())?;
                        parts::response_ok(response.status, &response.data)?;
                        applied.profile = true;
                    }
                    if has_user {
                        let input: VrchatCurrentUserUpdateInput =
                            serde_json::from_value(json!({ "params": user }))
                                .map_err(|e| e.to_string())?;
                        let response = h
                            .current_user_mutations()
                            .update_user(input)
                            .await
                            .map_err(|e| e.to_string())?;
                        parts::response_ok(response.status, &response.data)?;
                        applied.user = true;
                    }
                    if !remove_tags.is_empty() {
                        let input: VrchatCurrentUserTagsInput =
                            serde_json::from_value(json!({ "tags": remove_tags }))
                                .map_err(|e| e.to_string())?;
                        let response = h
                            .current_user_mutations()
                            .remove_tags(input)
                            .await
                            .map_err(|e| e.to_string())?;
                        parts::response_ok(response.status, &response.data)?;
                        applied.removed = remove_tags.clone();
                    }
                    for tag in add_tags {
                        let input: VrchatCurrentUserTagsInput =
                            serde_json::from_value(json!({ "tags": [tag.clone()] }))
                                .map_err(|e| e.to_string())?;
                        let response = h
                            .current_user_mutations()
                            .add_tags(input)
                            .await
                            .map_err(|e| e.to_string())?;
                        parts::response_ok(response.status, &response.data)?;
                        applied.added.push(tag);
                    }
                    Ok::<(), String>(())
                }
                .await;
                if !applied.removed.is_empty() || !applied.added.is_empty() {
                    // `refreshCurrentUser`: the languages read back.
                    let _ = h.refresh_current_user().await;
                }
                Ok((applied, outcome))
            })
            .await;
            let (applied, outcome) = match result {
                Ok(pair) => pair,
                Err(e) => (Applied::default(), Err(e)),
            };
            // Applied even when the dialog was closed under it (signing out).
            let _ = cx.update(|window, cx| {
                host::set_busy(DIALOG_ID, false, cx);
                // `applyCurrentUserSnapshot`.
                session.update(cx, |s, cx| {
                    if let Some(user) = s.current_user.as_object_mut() {
                        if applied.profile {
                            user.insert("bio".into(), json!(draft.bio));
                            user.insert("bioLinks".into(), json!(draft.bio_links));
                        }
                        if applied.user {
                            user.insert("pronouns".into(), json!(draft.pronouns));
                        }
                        if !applied.removed.is_empty() || !applied.added.is_empty() {
                            let mut tags: Vec<Value> = user
                                .get("tags")
                                .and_then(Value::as_array)
                                .cloned()
                                .unwrap_or_default();
                            tags.retain(|t| {
                                t.as_str()
                                    .is_none_or(|t| !applied.removed.iter().any(|r| r == t))
                            });
                            for tag in &applied.added {
                                if !tags.iter().any(|t| t.as_str() == Some(tag)) {
                                    tags.push(json!(tag));
                                }
                            }
                            user.insert("tags".into(), Value::Array(tags));
                        }
                    }
                    cx.notify();
                });
                match outcome {
                    Ok(()) => {
                        toast(
                            ToastKind::Success,
                            t("dialog.user.success.profile_details_updated", cx),
                            cx,
                        );
                        host::close(DIALOG_ID, window, cx);
                    }
                    Err(error) => {
                        let title: SharedString = if error.trim().is_empty() {
                            t("dialog.user.toast.failed_to_update_profile_details", cx)
                        } else {
                            error.into()
                        };
                        toast(ToastKind::Error, title, cx);
                    }
                }
                let _ = this.update(cx, |d, cx| {
                    d.saving = false;
                    // What went through is what the next save compares to;
                    // the inputs keep what is typed.
                    let languages = read_details(&d.session.read(cx).current_user).languages;
                    applied.rebase(&mut d.original, &draft, languages);
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn counted(&self, key: &str, length: usize, max: usize, cx: &App) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(label(t(key, cx), cx))
            .child(
                div()
                    .text_size(px(text::XS))
                    .text_color(theme(cx).palette().get("muted-foreground"))
                    .child(SharedString::from(format!("{length}/{max}"))),
            )
            .into_any_element()
    }

    /// `UserDialogProfileDetailsTab`'s social status row.
    fn status_row(&self, cx: &App) -> AnyElement {
        let p = theme(cx).palette().clone();
        let profile = &self.session.read(cx).current_user;
        let text_of = |key: &str| {
            profile
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let status = text_of("status");
        let description = text_of("statusDescription");
        let shown: SharedString = if description.trim().is_empty() {
            STATUS_OPTIONS
                .iter()
                .find(|(key, _)| *key == status)
                .map(|(_, key)| t(key, cx))
                .unwrap_or_default()
        } else {
            description.into()
        };
        let dot = p.get(match status.as_str() {
            "join me" => "status-joinme",
            "ask me" => "status-askme",
            "busy" => "status-busy",
            "offline" => "status-offline",
            _ => "status-online",
        });
        field()
            .child(label(t("dialog.user.label.social_status", cx), cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(crate::entity::user::user_status_dot(
                        crate::entity::user::StatusDot {
                            color: dot,
                            hollow: false,
                        },
                        8.,
                        crate::entity::user::DotVariant::Inline,
                        &p,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(text::SM))
                            .child(shown),
                    )
                    .child(hint_tooltip(
                        "profile-edit-status-tip",
                        Button::new("profile-edit-status", "")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconSm)
                            .icon("pencil")
                            .on_click(|_, window, cx| {
                                crate::dialogs::social_status::open(window, cx)
                            }),
                        t("dialog.user.action.edit_social_status", cx),
                    )),
            )
            .into_any_element()
    }

    /// The Details tab.
    fn details_tab(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        match self.load {
            Load::Ready => {}
            Load::Loading => {
                return loading_state(
                    "profile-edit-loading",
                    t("dialog.user.loading.loading", cx),
                    EmptyVariant::Page,
                    cx,
                )
                .into_any_element();
            }
            Load::Failed => {
                return empty_state(
                    t("common.error.failed_to_load_data", cx),
                    None,
                    EmptyVariant::Page,
                    cx,
                )
                .child(
                    Button::new("profile-edit-retry", t("common.action.retry", cx))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(move |_, window, cx| {
                            this.update(cx, |d, cx| d.load_profile(window, cx))
                        }),
                )
                .into_any_element();
            }
        }
        let saving = self.saving;
        let draft = self.draft(cx);
        let changed = draft != self.original;

        let language_options = language_items(self.config.as_ref(), &self.languages);
        let languages = multi_select(
            "user-profile-languages",
            t("dialog.user.label.languages", cx),
            t("dialog.user.action.select_language", cx),
            self.config.is_none().then(|| {
                t(
                    "dialog.user.label.vrchat_language_list_unavailable_using_local_language_codes",
                    cx,
                )
            }),
            language_options,
            self.languages.clone(),
            LIST_LIMIT,
            saving,
            DIALOG_WIDTH - 80.,
            {
                let this = this.clone();
                move |next, cx| {
                    this.update(cx, |d, cx| {
                        d.languages = normalize_language_keys(&next);
                        cx.notify();
                    })
                }
            },
            cx,
        );

        let mut links = field().child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(label(t("dialog.user.label.bio_links", cx), cx))
                .child({
                    let add = this.clone();
                    Button::new(
                        "profile-edit-add-link",
                        t("dialog.user.action.add_bio_link", cx),
                    )
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .icon("plus")
                    .disabled(saving || self.links.len() >= LIST_LIMIT)
                    .on_click(move |_, window, cx| add.update(cx, |d, cx| d.add_link(window, cx)))
                }),
        );
        for (i, state) in self.links.iter().enumerate() {
            let remove = this.clone();
            links = links.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(TextInput::new(state).disabled(saving)),
                    )
                    .child(hint_tooltip(
                        SharedString::from(format!("profile-edit-remove-link-tip-{i}")),
                        Button::new(
                            SharedString::from(format!("profile-edit-remove-link-{i}")),
                            "",
                        )
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::IconSm)
                        .icon("x")
                        .disabled(saving)
                        .on_click(move |_, window, cx| {
                            remove.update(cx, |d, cx| d.remove_link(i, window, cx))
                        }),
                        t("dialog.user.action.remove_bio_link", cx),
                    )),
            );
        }

        let cancel = this.clone();
        let save = this;
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.status_row(cx))
            .child(languages)
            .child(
                field()
                    .child(self.counted(
                        "dialog.user.label.pronouns",
                        js_length(&draft.pronouns),
                        PRONOUNS_MAX,
                        cx,
                    ))
                    .child(TextInput::new(&self.pronouns).disabled(saving)),
            )
            .child(links)
            .child(
                field()
                    .child(self.counted(
                        "dialog.user.label.bio",
                        js_length(&draft.bio),
                        BIO_MAX,
                        cx,
                    ))
                    .child(text_area(&self.bio, window, cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("user-profile-cancel", t("common.actions.cancel", cx))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .disabled(saving || !changed)
                            .on_click(move |_, window, cx| {
                                cancel.update(cx, |d, cx| d.reset_draft(window, cx))
                            }),
                    )
                    .child(
                        Button::new("user-profile-save", t("dialog.user.action.update", cx))
                            .size(ButtonSize::Sm)
                            .loading(saving)
                            .disabled(saving || !changed)
                            .on_click(move |_, window, cx| {
                                save.update(cx, |d, cx| d.save(window, cx))
                            }),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ProfileEditDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.decorations.update(cx, |d, cx| d.reload_changed(cx));
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let tab = TABS[self.tab];
        let saving = self.saving;
        let close = move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
            // The save reports its result here.
            if !saving {
                host::close(DIALOG_ID, window, cx)
            }
        };
        let body: AnyElement = match tab {
            Tab::Details => self.details_tab(window, cx),
            Tab::UserIcon | Tab::Banner => match &self.media {
                Some(media) => media.clone().into_any_element(),
                None => div().into_any_element(),
            },
            Tab::IconFrame | Tab::ProfileEffect | Tab::NameplateEffect => {
                slot_picker(&self.decorations, tab.slot().unwrap_or(0), window, cx)
            }
            Tab::Background => self.background.clone().into_any_element(),
        };
        let labels: Vec<SharedString> = TABS.iter().map(|t_| t(t_.label_key(), cx)).collect();
        let tabs = Tabs::new("user-profile-edit-tabs", labels)
            .selected(self.tab)
            .on_select(move |index, window, cx| {
                this.update(cx, |d, cx| d.select_tab(index, window, cx))
            });
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap(px(12.))
            .text_color(p.get("foreground"))
            .child(
                page_toolbar()
                    .child(page_back_button(
                        "profile-edit-back",
                        t("common.actions.back", cx),
                        close,
                        cx,
                    ))
                    .child(page_title(t("dialog.user.actions.edit_profile", cx), cx)),
            )
            .child(
                ScrollArea::new("profile-edit-tabs-scroll")
                    .horizontal()
                    .flex_none()
                    .w_full()
                    .h(px(40.))
                    .child(tabs),
            )
            .child(
                div().flex_1().min_h_0().child(
                    ScrollArea::new(SharedString::from(format!(
                        "profile-edit-body-{}",
                        self.tab
                    )))
                    .size_full()
                    .child(div().flex().flex_col().p(px(4.)).pr(px(12.)).child(body)),
                ),
            )
    }
}

/// `openSelfProfileEditor`: opens the editor on your own profile.
pub fn open(window: &mut Window, cx: &mut App) {
    let Some(session) = cx.try_global::<AppSession>().map(|s| s.0.clone()) else {
        return;
    };
    if session.read(cx).current_user.get("id").is_none() {
        return;
    }
    let state = cx.new(|cx| ProfileEditDialog::new(session, window, cx));
    let mut spec =
        DialogSpec::popover(|viewport| DIALOG_WIDTH.min(f32::from(viewport.width) - 32.));
    spec.height = Some(dialog_height);
    spec.close_button = false;
    host::open(DIALOG_ID, state, spec, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partly_failed_save_moves_only_what_was_written() {
        let details = |bio: &str, pronouns: &str, language: &str| Details {
            bio: bio.into(),
            bio_links: vec![format!("https://{bio}")],
            pronouns: pronouns.into(),
            languages: vec![language.into()],
        };
        let draft = details("new", "they", "jpn");
        let mut original = details("old", "she", "eng");
        let applied = Applied {
            profile: true,
            ..Applied::default()
        };
        applied.rebase(&mut original, &draft, vec!["fra".into()]);
        assert_eq!(original.bio, "new");
        assert_eq!(original.bio_links, draft.bio_links);
        assert_eq!(original.pronouns, "she");
        assert_eq!(original.languages, ["eng"]);
        let applied = Applied {
            user: true,
            added: vec!["language_fra".into()],
            ..Applied::default()
        };
        applied.rebase(&mut original, &draft, vec!["fra".into()]);
        assert_eq!(original.pronouns, "they");
        assert_eq!(original.languages, ["fra"]);
    }
}
