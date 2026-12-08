//! The VRChat config editor (`VRChatConfigDialog.tsx`): `config.json`'s
//! cache, picture and camera settings (the other keys are kept as read),
//! the asset cache's size, sweep and delete, and the save, which can clean
//! the old cache when its location changes.
//!
//! Nothing here writes on its own: the config is written only by Save, and
//! the cache only by its sweep and delete buttons.

mod model;

use gpui::{
    div, prelude::*, AnyElement, AnyWindowHandle, App, Context, Entity, FontWeight,
    PathPromptOptions, SharedString, Window,
};
use gpui_component::input::InputState;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant, Checkbox};
use vrcx_0_native_kit::extras::MONO;
use vrcx_0_native_kit::forms::{field, field_row, label, NumberField};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{input_state, TextInput};
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::overlay::{hint_tooltip, Select};
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::{css_size, px};
use vrcx_0_native_kit::theme::{text, theme};

use self::model::{
    apply_resolution, config_field_text, js_parse_int, normalize_for_save, parse_vrchat_config,
    resolution_key, row_key, to_tab_json, Resolution, VrchatConfig, CAMERA_RESOLUTIONS,
    MIN_CACHE_SIZE_GB, SCREENSHOT_RESOLUTIONS,
};
use super::super::host;
use super::super::settings_integration_ui::{footer, header};
use crate::backend::Backend;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::session::Session;

const DIALOG: &str = "tools-vrchat-config";
/// `links.vrchatDocsConfigurationFile`.
const DOCS_URL: &str = "https://docs.vrchat.com/docs/configuration-file";

/// `max-w-3xl` (768px) inside the viewport's `calc(100% - 2rem)`.
fn width_3xl(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    768f32.min(f32::from(viewport.width) - 32.)
}

/// A text field of the form: its config key and the text it started with,
/// so an untouched field leaves the config's own value alone.
struct Field {
    key: &'static str,
    state: Entity<InputState>,
    initial: String,
}

struct ConfigDialog {
    session: Entity<Session>,
    config: VrchatConfig,
    cache_size: Field,
    cache_expiry: Field,
    cache_directory: Field,
    picture_folder: Field,
    fov: Field,
    cache_size_text: String,
    cache_size_bytes: i64,
    loading: bool,
    /// `loadRequestRef`: a newer load (or the dialog closing) wins.
    request: u64,
}

/// `{ picture_output_split_by_date: true }`, the form's starting config.
fn default_config() -> VrchatConfig {
    let mut config = VrchatConfig::new();
    config.insert("picture_output_split_by_date".into(), true.into());
    config
}

impl ConfigDialog {
    fn fields(&self) -> [&Field; 5] {
        [
            &self.cache_size,
            &self.cache_expiry,
            &self.cache_directory,
            &self.picture_folder,
            &self.fov,
        ]
    }

    /// The config with the text fields' edits applied (`onValueChange`).
    fn current(&self, cx: &App) -> VrchatConfig {
        let mut config = self.config.clone();
        for field in self.fields() {
            let text = field.state.read(cx).value().to_string();
            if text != field.initial {
                config.insert(field.key.to_string(), serde_json::Value::String(text));
            }
        }
        config
    }

    fn backend(&self, cx: &App) -> Option<Backend> {
        self.session.read(cx).backend.clone()
    }

    fn game_running(&self, cx: &App) -> bool {
        self.session.read(cx).game_running
    }

    /// `refreshCacheSize`'s outcome.
    fn set_cache_size(&mut self, bytes: i64) {
        self.cache_size_bytes = bytes;
        self.cache_size_text = if bytes > 0 {
            format!("{:.2} GB", bytes as f64 / 1024. / 1024. / 1024.)
        } else {
            "0 GB".into()
        };
    }

    fn set_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
        self.loading = loading;
        cx.notify();
    }
}

fn config_field(key: &'static str, placeholder: &str, window: &mut Window, cx: &mut App) -> Field {
    Field {
        key,
        state: input_state(placeholder, "", window, cx),
        initial: String::new(),
    }
}

/// Opens the dialog and reads the config and the cache size.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let cache_size = config_field("cache_size", &MIN_CACHE_SIZE_GB.to_string(), window, cx);
    let cache_expiry = config_field("cache_expiry_delay", "30", window, cx);
    let cache_directory = config_field(
        "cache_directory",
        r"%AppData%\..\LocalLow\VRChat\VRChat",
        window,
        cx,
    );
    let picture_folder = config_field(
        "picture_output_folder",
        r"%UserProfile%\Pictures\VRChat",
        window,
        cx,
    );
    let fov = config_field("fpv_steadycam_fov", "50", window, cx);
    let dialog = cx.new(|_| ConfigDialog {
        session: session.clone(),
        config: default_config(),
        cache_size,
        cache_expiry,
        cache_directory,
        picture_folder,
        fov,
        cache_size_text: String::new(),
        cache_size_bytes: 0,
        loading: false,
        request: 0,
    });
    let footer_dialog = dialog.clone();
    let close_dialog = dialog.clone();
    let mut spec =
        host::DialogSpec::popover(width_3xl).footer(move |_, cx| footer_bar(&footer_dialog, cx));
    spec.on_close = Some(Box::new(move |_, cx| {
        // `loadRequestRef.current += 1`.
        close_dialog.update(cx, |d, _| d.request += 1);
    }));
    host::open(DIALOG, dialog.clone(), spec, window, cx);
    load(&dialog, window, cx);
}

/// `loadConfig`: the config file and the cache size.
fn load(dialog: &Entity<ConfigDialog>, window: &mut Window, cx: &mut App) {
    let (request, backend) = dialog.update(cx, |d, cx| {
        d.request += 1;
        d.set_loading(true, cx);
        (d.request, d.backend(cx))
    });
    let Some(backend) = backend else {
        dialog.update(cx, |d, cx| d.set_loading(false, cx));
        return;
    };
    let (dialog, handle) = (dialog.clone(), window.window_handle());
    cx.spawn(async move |cx| {
        let json = backend
            .call(|_| {
                vrcx_0_host_desktop::shell_actions::read_config_file_safe()
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|| Err(String::new()));
        let bytes = backend
            .call(|_| vrcx_0_host_desktop::asset_bundle_cache::cache_size())
            .await
            .unwrap_or(0);
        cx.update(|cx| {
            if dialog.read(cx).request != request {
                return;
            }
            let parsed = json.and_then(|json| parse_vrchat_config(&json));
            let _ = handle.update(cx, |_, window, cx| {
                dialog.update(cx, |d, cx| {
                    d.set_cache_size(bytes);
                    d.loading = false;
                    match parsed {
                        Ok(parsed) => apply_loaded(d, parsed, window, cx),
                        Err(error) => {
                            let fallback = t(
                                "host.system_dialogs.toast.failed_to_load_vrchat_configuration",
                                cx,
                            );
                            toast(ToastKind::Error, user_facing_error(&error, &fallback), cx);
                        }
                    }
                    cx.notify();
                });
            });
        });
    })
    .detach();
}

/// `setConfig({ picture_output_split_by_date: true, ...parsed })` and the
/// fields' text.
fn apply_loaded(
    d: &mut ConfigDialog,
    parsed: VrchatConfig,
    window: &mut Window,
    cx: &mut Context<ConfigDialog>,
) {
    let mut config = default_config();
    config.extend(parsed);
    for field in [
        &mut d.cache_size,
        &mut d.cache_expiry,
        &mut d.cache_directory,
        &mut d.picture_folder,
        &mut d.fov,
    ] {
        field.initial = config_field_text(&config, field.key);
        let text = field.initial.clone();
        field
            .state
            .update(cx, |state, cx| state.set_value(text, window, cx));
    }
    d.config = config;
}

/// `refreshCacheSize`, then `setLoading(false)` (`handleRefreshCacheSize`
/// and the end of a sweep or delete).
fn refresh_cache_size(dialog: &Entity<ConfigDialog>, cx: &mut App) {
    let Some(backend) = dialog.read(cx).backend(cx) else {
        return;
    };
    dialog.update(cx, |d, cx| d.set_loading(true, cx));
    let dialog = dialog.clone();
    cx.spawn(async move |cx| {
        let bytes = backend
            .call(|_| vrcx_0_host_desktop::asset_bundle_cache::cache_size())
            .await
            .unwrap_or(0);
        cx.update(|cx| {
            dialog.update(cx, |d, cx| {
                d.set_cache_size(bytes);
                d.set_loading(false, cx);
            });
        });
    })
    .detach();
}

/// `openFolderBrowser`: a folder dialog, then the field holds the path.
fn browse(dialog: &Entity<ConfigDialog>, key: &'static str, window: &mut Window, cx: &mut App) {
    let state = dialog
        .read(cx)
        .fields()
        .iter()
        .find(|f| f.key == key)
        .map(|f| f.state.clone());
    let Some(state) = state else {
        return;
    };
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: None,
    });
    let handle = window.window_handle();
    cx.spawn(async move |cx| match receiver.await {
        Ok(Ok(Some(paths))) => {
            if let Some(path) = paths.first() {
                let path = path.to_string_lossy().into_owned();
                cx.update(|cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        state.update(cx, |s, cx| s.set_value(path, window, cx));
                    });
                });
            }
        }
        Ok(Err(error)) => cx.update(|cx| {
            let fallback = t("host.system_dialogs.toast.failed_to_select_folder", cx);
            toast(
                ToastKind::Error,
                user_facing_error(&error.to_string(), &fallback),
                cx,
            );
        }),
        _ => {}
    })
    .detach();
}

/// `handleSweepCache`: trims the cache to `cache_size` GB (at least 30).
fn sweep(dialog: &Entity<ConfigDialog>, cx: &mut App) {
    let (config, bytes, running, backend) = {
        let d = dialog.read(cx);
        (
            d.current(cx),
            d.cache_size_bytes,
            d.game_running(cx),
            d.backend(cx),
        )
    };
    let configured = js_parse_int(&config_field_text(&config, "cache_size"));
    let max_gb = configured
        .unwrap_or(MIN_CACHE_SIZE_GB)
        .max(MIN_CACHE_SIZE_GB);
    let max_bytes = max_gb * 1024 * 1024 * 1024;
    if bytes > max_bytes && running {
        return toast(
            ToastKind::Error,
            t("dialog.config_json.close_vrchat_before_cleanup", cx),
            cx,
        );
    }
    let Some(backend) = backend else {
        return;
    };
    dialog.update(cx, |d, cx| d.set_loading(true, cx));
    let dialog = dialog.clone();
    cx.spawn(async move |cx| {
        let removed = backend
            .call(move |_| vrcx_0_host_desktop::asset_bundle_cache::sweep_cache_to_size(max_bytes))
            .await;
        cx.update(|cx| {
            match removed {
                Some(removed) => toast(
                    ToastKind::Success,
                    t_with(
                        "host.system_dialogs.toast.removed_value_cache_entries",
                        &[("value", removed.len().to_string())],
                        cx,
                    ),
                    cx,
                ),
                None => toast(
                    ToastKind::Error,
                    t("host.system_dialogs.toast.failed_to_sweep_asset_cache", cx),
                    cx,
                ),
            }
            refresh_cache_size(&dialog, cx);
        });
    })
    .detach();
}

/// `handleDeleteAllCache`: after a confirm, deletes the whole cache.
fn delete_all(dialog: &Entity<ConfigDialog>, window: &mut Window, cx: &mut App) {
    if dialog.read(cx).game_running(cx) {
        return toast(
            ToastKind::Error,
            t("dialog.config_json.close_vrchat_before_cleanup", cx),
            cx,
        );
    }
    let dialog = dialog.clone();
    confirm(
        Confirm {
            title: t("confirm.title", cx).to_string(),
            description: t("confirm.clear_cache", cx).to_string(),
            confirm_text: t("dialog.config_json.delete_cache", cx).to_string(),
            cancel_text: t("dialog.config_json.cancel", cx).to_string(),
            destructive: true,
        },
        move |ok, _, cx| {
            if !ok {
                return;
            }
            let Some(backend) = dialog.read(cx).backend(cx) else {
                return;
            };
            dialog.update(cx, |d, cx| d.set_loading(true, cx));
            cx.spawn(async move |cx| {
                let result = backend
                    .call(|_| {
                        vrcx_0_host_desktop::asset_bundle_cache::delete_all_cache()
                            .map_err(|e| e.to_string())
                    })
                    .await
                    .unwrap_or_else(|| Err(String::new()));
                cx.update(|cx| {
                    match result {
                        Ok(()) => toast(ToastKind::Success, t("message.cache.deleted", cx), cx),
                        Err(error) => {
                            let fallback =
                                t("host.system_dialogs.toast.failed_to_delete_asset_cache", cx);
                            toast(ToastKind::Error, user_facing_error(&error, &fallback), cx);
                        }
                    }
                    refresh_cache_size(&dialog, cx);
                });
            })
            .detach();
        },
        window,
        cx,
    );
}

/// `handleSave`: asks whether the cache location changes, then writes.
fn save(dialog: &Entity<ConfigDialog>, window: &mut Window, cx: &mut App) {
    let (json, cache_bytes, backend) = {
        let d = dialog.read(cx);
        (
            to_tab_json(&normalize_for_save(&d.current(cx))),
            d.cache_size_bytes,
            d.backend(cx),
        )
    };
    let Some(backend) = backend else {
        return;
    };
    dialog.update(cx, |d, cx| d.set_loading(true, cx));
    let (dialog, handle) = (dialog.clone(), window.window_handle());
    cx.spawn(async move |cx| {
        let check = json.clone();
        let changed = backend
            .call(move |_| {
                use vrcx_0_host_desktop::shell_actions as shell;
                let normalized = shell::normalize_config_file_json(&check)?;
                shell::vrchat_cache_location_would_change(&normalized)
            })
            .await;
        cx.update(|cx| {
            let changed = match changed {
                Some(Ok(changed)) => changed,
                other => {
                    let error = match other {
                        Some(Err(error)) => error.to_string(),
                        _ => String::new(),
                    };
                    return save_failed(&dialog, &error, cx);
                }
            };
            if !(changed && cache_bytes > 0) {
                return write(&dialog, backend, json, false, handle, cx);
            }
            let _ = handle.update(cx, |_, window, cx| {
                ask_cleanup(&dialog, backend, json, handle, window, cx)
            });
        });
    })
    .detach();
}

/// The cache-location confirm: clean the old cache, keep it, or cancel.
/// The alert has two buttons, so "keep" and "cancel" are a second confirm.
fn ask_cleanup(
    dialog: &Entity<ConfigDialog>,
    backend: Backend,
    json: String,
    handle: AnyWindowHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let title = t("dialog.config_json.cache_location_changed", cx).to_string();
    let description = t_with(
        "dialog.config_json.old_cache_cleanup_description",
        &[("size", dialog.read(cx).cache_size_text.clone())],
        cx,
    )
    .to_string();
    let keep = Confirm {
        title: title.clone(),
        description: description.clone(),
        confirm_text: t("dialog.config_json.keep_old_cache", cx).to_string(),
        cancel_text: t("dialog.config_json.cancel", cx).to_string(),
        destructive: false,
    };
    let clean = Confirm {
        title,
        description,
        confirm_text: t("dialog.config_json.clean_old_cache", cx).to_string(),
        cancel_text: t("dialog.config_json.keep_old_cache", cx).to_string(),
        destructive: true,
    };
    let dialog = dialog.clone();
    confirm(
        clean,
        move |ok, window, cx| {
            if ok {
                if dialog.read(cx).game_running(cx) {
                    toast(
                        ToastKind::Error,
                        t("dialog.config_json.close_vrchat_before_cleanup", cx),
                        cx,
                    );
                    dialog.update(cx, |d, cx| d.set_loading(false, cx));
                    return;
                }
                return write(&dialog, backend, json, true, handle, cx);
            }
            let next = dialog.clone();
            confirm(
                keep,
                move |ok, _, cx| {
                    if ok {
                        write(&next, backend, json, false, handle, cx);
                    } else {
                        next.update(cx, |d, cx| d.set_loading(false, cx));
                    }
                },
                window,
                cx,
            );
        },
        window,
        cx,
    );
}

fn save_failed(dialog: &Entity<ConfigDialog>, error: &str, cx: &mut App) {
    let fallback = t(
        "host.system_dialogs.toast.failed_to_save_vrchat_configuration",
        cx,
    );
    toast(ToastKind::Error, user_facing_error(error, &fallback), cx);
    dialog.update(cx, |d, cx| d.set_loading(false, cx));
}

/// `writeVrchatConfigFile` or `writeVrchatConfigFileWithCacheCleanup`, then
/// the toasts and closing the dialog.
fn write(
    dialog: &Entity<ConfigDialog>,
    backend: Backend,
    json: String,
    clean_old_cache: bool,
    handle: AnyWindowHandle,
    cx: &mut App,
) {
    let dialog = dialog.clone();
    cx.spawn(async move |cx| {
        let result = backend
            .call(move |_| {
                use vrcx_0_host_desktop::shell_actions as shell;
                let normalized = shell::normalize_config_file_json(&json)?;
                if clean_old_cache {
                    shell::write_config_file_with_cache_cleanup(&normalized)
                        .map(|result| result.old_cache_cleanup_error)
                } else {
                    shell::write_config_file(&normalized).map(|()| None)
                }
            })
            .await;
        cx.update(|cx| match result {
            Some(Ok(cleanup_error)) => {
                toast(
                    ToastKind::Success,
                    t("dialog.system.success.saved_vrchat_config", cx),
                    cx,
                );
                if let Some(error) = cleanup_error {
                    let fallback = t("host.system_dialogs.toast.failed_to_delete_asset_cache", cx);
                    toast(ToastKind::Error, user_facing_error(&error, &fallback), cx);
                }
                dialog.update(cx, |d, cx| d.set_loading(false, cx));
                let _ = handle.update(cx, |_, window, cx| host::close(DIALOG, window, cx));
            }
            Some(Err(error)) => save_failed(&dialog, &error.to_string(), cx),
            None => save_failed(&dialog, "", cx),
        });
    })
    .detach();
}

fn footer_bar(dialog: &Entity<ConfigDialog>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let loading = dialog.read(cx).loading;
    let save_dialog = dialog.clone();
    footer(
        vec![
            Button::new(
                "vrchat-config-docs",
                t("dialog.config_json.vrchat_docs", cx),
            )
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .icon("external-link")
            .text_color(p.get("muted-foreground"))
            .on_click(|_, _, cx| cx.open_url(DOCS_URL))
            .into_any_element(),
            div().flex_1().into_any_element(),
            Button::new("vrchat-config-cancel", t("dialog.config_json.cancel", cx))
                .variant(ButtonVariant::Outline)
                .on_click(|_, window, cx| host::close(DIALOG, window, cx))
                .into_any_element(),
            Button::new("vrchat-config-save", t("dialog.config_json.save", cx))
                .icon("save")
                .disabled(loading)
                .on_click(move |_, window, cx| save(&save_dialog, window, cx))
                .into_any_element(),
        ],
        cx,
    )
}

/// `FieldLegend`: `mb-1.5 text-base font-medium`.
fn legend(text_value: SharedString) -> gpui::Div {
    div()
        .mb(px(6.))
        .text_size(px(text::BASE))
        .line_height(px(text::BASE_LINE))
        .font_weight(FontWeight::MEDIUM)
        .child(text_value)
}

/// `FieldSet`: `flex flex-col gap-4`.
fn field_set() -> gpui::Div {
    div().flex().flex_col().gap(px(16.))
}

/// A config flag the way `Boolean(config[key])` reads it.
fn flag(config: &VrchatConfig, key: &str) -> bool {
    use serde_json::Value;
    match config.get(key) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

impl ConfigDialog {
    /// `ConfigNumberField`.
    fn number_field(
        &self,
        field_ref: &Field,
        label_key: &str,
        min: Option<f64>,
        width: f32,
        cx: &App,
    ) -> AnyElement {
        let mut number = NumberField::new(
            SharedString::from(format!("config-json-{}", field_ref.key)),
            &field_ref.state,
        )
        .width(width);
        if let Some(min) = min {
            number = number.min(min);
        }
        div()
            .w(px(width))
            .child(
                field()
                    .child(label(t(label_key, cx), cx))
                    .child(div().flex().child(number)),
            )
            .into_any_element()
    }

    /// `ConfigPathField`: an input with a Browse button.
    fn path_field(
        &self,
        this: &Entity<Self>,
        field_ref: &Field,
        label_key: &str,
        cx: &App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let (browse_this, key) = (this.clone(), field_ref.key);
        field()
            .child(label(t(label_key, cx), cx))
            .child(
                TextInput::new(&field_ref.state).suffix(
                    Button::new(
                        SharedString::from(format!("config-json-browse-{key}")),
                        t("dialog.screenshot_metadata.browse", cx),
                    )
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .icon("folder-open")
                    .text_color(p.get("muted-foreground"))
                    .on_click(move |_, window, cx| browse(&browse_this, key, window, cx)),
                ),
            )
            .into_any_element()
    }

    /// `ResolutionSelect` for `<prefix>_width` / `_height`.
    fn resolution_select(
        &self,
        this: &Entity<Self>,
        label_key: &str,
        prefix: &'static str,
        rows: &'static [Resolution],
        width: f32,
        cx: &App,
    ) -> AnyElement {
        let current = resolution_key(
            &config_field_text(&self.config, &format!("{prefix}_width")),
            &config_field_text(&self.config, &format!("{prefix}_height")),
        );
        let keys: Vec<String> = rows.iter().map(row_key).collect();
        let mut labels: Vec<SharedString> = rows.iter().map(|r| r.name.into()).collect();
        // A size the list does not know shows as its key.
        let selected = match keys.iter().position(|k| *k == current) {
            Some(ix) => ix,
            None => {
                labels.push(current.clone().into());
                labels.len() - 1
            }
        };
        let this = this.clone();
        div()
            .w(px(width))
            .child(
                field().child(label(t(label_key, cx), cx)).child(
                    div().flex().child(
                        Select::new(
                            SharedString::from(format!("config-json-{prefix}")),
                            labels,
                            selected,
                            width,
                        )
                        .on_change(move |index, _, cx| {
                            let Some(key) = keys.get(index) else {
                                return;
                            };
                            this.update(cx, |d, cx| {
                                apply_resolution(&mut d.config, prefix, Some(key));
                                cx.notify();
                            });
                        }),
                    ),
                ),
            )
            .into_any_element()
    }

    /// A `Checkbox` beside its `FieldLabel` (`htmlFor` toggles it).
    fn check_field(
        &self,
        this: &Entity<Self>,
        id: &'static str,
        key: &'static str,
        checked: bool,
        text_value: SharedString,
        cx: &App,
    ) -> AnyElement {
        let (box_this, label_this) = (this.clone(), this.clone());
        field_row()
            .child(Checkbox::new(id, checked).on_change(move |value, _, cx| {
                box_this.update(cx, |d, cx| {
                    d.config.insert(key.to_string(), value.into());
                    cx.notify();
                });
            }))
            .child(
                label(text_value, cx)
                    .id(SharedString::from(format!("{id}-label")))
                    .flex_auto()
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        label_this.update(cx, |d, cx| {
                            d.config.insert(key.to_string(), (!checked).into());
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }
}

impl Render for ConfigDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        // `sm:grid-cols-2` / `sm:grid-cols-3` inside the dialog's padding.
        let viewport = css_size(window.viewport_size());
        let inner = (width_3xl(viewport) - 32.).max(0.);
        let wide = f32::from(viewport.width) >= 640.;
        let (half, third) = if wide {
            ((inner - 16.) / 2., (inner - 32.) / 3.)
        } else {
            (inner, inner)
        };
        let row = |children: Vec<AnyElement>| {
            div()
                .flex()
                .flex_wrap()
                .gap(px(16.))
                .children(children)
                .into_any_element()
        };

        let refresh_this = this.clone();
        let loading = self.loading;
        let (sweep_this, delete_this) = (this.clone(), this.clone());
        let cache_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(16.))
            .gap_y(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .text_color(p.get("muted-foreground"))
                            .child(t("dialog.config_json.cache_size", cx)),
                    )
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(px(text::BASE))
                            .line_height(px(text::BASE_LINE))
                            .child(self.cache_size_text.clone()),
                    )
                    .child(hint_tooltip(
                        "config-json-refresh-tip",
                        Button::new("config-json-refresh", "")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::IconXsMd)
                            .icon("refresh-cw")
                            .loading(loading)
                            .on_click(move |_, _, cx| refresh_cache_size(&refresh_this, cx)),
                        t("dialog.config_json.refresh", cx),
                    )),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Button::new("config-json-sweep", t("dialog.config_json.sweep_cache", cx))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .icon("sparkles")
                            .disabled(loading)
                            .on_click(move |_, _, cx| sweep(&sweep_this, cx)),
                    )
                    .child(
                        Button::new(
                            "config-json-delete-cache",
                            t("dialog.config_json.delete_cache", cx),
                        )
                        .variant(ButtonVariant::Destructive)
                        .size(ButtonSize::Sm)
                        .icon("trash-2")
                        .disabled(loading)
                        .on_click(move |_, window, cx| delete_all(&delete_this, window, cx)),
                    ),
            );

        let cache_set = field_set()
            .child(legend(t("dialog.config_json.section_cache", cx)))
            .child(row(vec![
                self.number_field(
                    &self.cache_size,
                    "dialog.config_json.max_cache_size",
                    Some(MIN_CACHE_SIZE_GB as f64),
                    half,
                    cx,
                ),
                self.number_field(
                    &self.cache_expiry,
                    "dialog.config_json.cache_expiry_delay",
                    Some(30.),
                    half,
                    cx,
                ),
            ]))
            .child(self.path_field(
                &this,
                &self.cache_directory,
                "dialog.config_json.cache_directory",
                cx,
            ))
            .child(cache_row);

        let pictures_set = field_set()
            .child(legend(t("dialog.config_json.section_pictures", cx)))
            .child(self.path_field(
                &this,
                &self.picture_folder,
                "dialog.config_json.picture_directory",
                cx,
            ))
            .child(row(vec![self.resolution_select(
                &this,
                "dialog.config_json.screenshot_resolution",
                "screenshot_res",
                SCREENSHOT_RESOLUTIONS,
                half,
                cx,
            )]))
            .child(self.check_field(
                &this,
                "vrchat-config-picture-sort-by-date",
                "picture_output_split_by_date",
                flag(&self.config, "picture_output_split_by_date"),
                t("dialog.config_json.picture_sort_by_date", cx),
                cx,
            ));

        let camera_set = field_set()
            .child(legend(t("dialog.config_json.section_camera", cx)))
            .child(row(vec![
                self.number_field(
                    &self.fov,
                    "dialog.config_json.fpv_steadycam_fov",
                    None,
                    third,
                    cx,
                ),
                self.resolution_select(
                    &this,
                    "dialog.config_json.camera_resolution",
                    "camera_res",
                    CAMERA_RESOLUTIONS,
                    third,
                    cx,
                ),
                self.resolution_select(
                    &this,
                    "dialog.config_json.spout_resolution",
                    "camera_spout_res",
                    SCREENSHOT_RESOLUTIONS,
                    third,
                    cx,
                ),
            ]));

        // `FieldSeparator`: `-my-2 h-5` with a centred hairline.
        let separator = div()
            .h(px(20.))
            .my(px(-8.))
            .flex()
            .items_center()
            .child(div().h(px(1.)).w_full().bg(p.get("border")));

        let description = format!(
            "{} {}",
            t("dialog.config_json.description1", cx),
            t("dialog.config_json.description2", cx)
        );
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("dialog.config_json.header", cx),
                description.into(),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(cache_set)
                    .child(pictures_set)
                    .child(camera_set)
                    .child(separator)
                    .child(self.check_field(
                        &this,
                        "vrchat-config-disable-rich-presence",
                        "disableRichPresence",
                        flag(&self.config, "disableRichPresence"),
                        t("dialog.config_json.disable_discord_presence", cx),
                        cx,
                    )),
            )
    }
}
