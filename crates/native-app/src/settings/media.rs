//! The Media tab (`SettingsMediaTab.tsx`, `mediaSection.ts`): screenshot
//! helper, the user-content folder, instance prints, stickers and emoji.
//!
//! Every setting is stored through [`Prefs`] in the TSX's config keys. The
//! screenshot helper, print/sticker/emoji saving and auto-delete settings
//! are consumed by the desktop runtime from the config rows; the native app
//! itself only reads none of them.

use gpui::{div, prelude::*, AnyElement, AnyView, App, Context, Entity, PathPromptOptions, Window};
use gpui_component::input::InputState;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;

use super::fields::{self, card, switch_row, switch_row_with, tab_page, Row};
use super::state::{default_int, Prefs};
use super::TabEnv;
use crate::entity::actions::toast;
use crate::entity::modal::{confirm, Confirm};
use crate::revisions::{self, Topic};

const HEADER: &str = "view.settings.advanced.advanced";

/// `PRINT_AUTO_DELETE_LIMIT_MIN` / `MAX` / default.
const LIMIT_MIN: i64 = 30;
const LIMIT_MAX: i64 = 60;

pub fn view(env: &TabEnv, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| MediaTab::new(env.clone(), window, cx)).into()
}

/// `normalizeAutoDeletePrintsLimit`.
fn normalize_limit(text: &str) -> i64 {
    text.trim()
        .parse::<f64>()
        .map(|v| (v.trunc() as i64).clamp(LIMIT_MIN, LIMIT_MAX))
        .unwrap_or(LIMIT_MAX)
}

struct MediaTab {
    env: TabEnv,
    prefs: Prefs,
    limit: Entity<InputState>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl MediaTab {
    fn new(env: TabEnv, window: &mut Window, cx: &mut Context<Self>) -> Self {
        env.watch(cx);
        let prefs = env.prefs.clone();
        let current = normalize_limit(&prefs.int("autoDeletePrintsLimit", cx).to_string());
        let limit = fields::number_state(current, window, cx);
        let subscription = fields::on_commit(&limit, window, cx, |this, text, window, cx| {
            // `onAutoDeletePrintsLimitBlur`.
            let value = normalize_limit(&text);
            this.prefs.set_int("autoDeletePrintsLimit", value, cx);
            this.limit.update(cx, |input, cx| {
                input.set_value(value.to_string(), window, cx)
            });
        });
        Self {
            env,
            prefs,
            limit,
            _subscriptions: vec![subscription],
        }
    }
}

/// Runs `f` on the backend, then `done` with its result.
fn run_backend<T, F>(
    env: &TabEnv,
    f: F,
    done: impl FnOnce(Result<T, String>, &mut App) + 'static,
    cx: &mut App,
) where
    T: Send + 'static,
    F: FnOnce(
            std::sync::Arc<vrcx_0_runtime_host_desktop::DesktopRuntimeHostState>,
        ) -> Result<T, String>
        + Send
        + 'static,
{
    let backend = env.session.read(cx).backend.clone();
    cx.spawn(async move |cx| {
        let result = match backend {
            Some(backend) => backend
                .call_async(move |host| async move { f(host) })
                .await
                .unwrap_or_else(|| Err("runtime stopped".into())),
            None => Err("not signed in".into()),
        };
        cx.update(|cx| done(result, cx));
    })
    .detach();
}

/// `deleteAllScreenshotMetadata`.
fn delete_all_metadata(env: &TabEnv, window: &mut Window, cx: &mut App) {
    let env = env.clone();
    confirm(
        Confirm {
            details: String::new(),
            title: t(
                &format!("{HEADER}.delete_all_screenshot_metadata.button"),
                cx,
            )
            .to_string(),
            description: t(&format!("{HEADER}.delete_all_screenshot_metadata.ask"), cx).to_string(),
            confirm_text: t(
                &format!("{HEADER}.delete_all_screenshot_metadata.confirm_yes"),
                cx,
            )
            .to_string(),
            cancel_text: t(
                &format!("{HEADER}.delete_all_screenshot_metadata.confirm_no"),
                cx,
            )
            .to_string(),
            destructive: true,
        },
        move |ok, _, cx| {
            if !ok {
                return;
            }
            run_backend(
                &env,
                |host| {
                    host.screenshots()
                        .delete_all_metadata()
                        .map_err(|e| e.to_string())
                },
                |result, cx| match result {
                    Ok(()) => {
                        revisions::bump(Topic::Screenshots, cx);
                        toast(
                            ToastKind::Success,
                            t("view.settings.success.screenshot_metadata_removed", cx),
                            cx,
                        )
                    }
                    Err(error) => toast(ToastKind::Error, error, cx),
                },
                cx,
            );
        },
        window,
        cx,
    );
}

/// `prefs.userGeneratedContentPath`, `None` when unset.
fn ugc_path_override(prefs: &Prefs, cx: &App) -> Option<String> {
    let path = prefs.string("userGeneratedContentPath", cx);
    (!path.is_empty()).then_some(path)
}

/// `openUGCPhotosFolder(prefs.userGeneratedContentPath)`.
fn open_ugc_folder(prefs: &Prefs, cx: &mut App) {
    if let Err(error) =
        vrcx_0_host_desktop::shell_actions::open_ugc_photos_folder(ugc_path_override(prefs, cx))
    {
        toast(ToastKind::Error, error.to_string(), cx);
    }
}

/// `openUgcFolderSelector`: a folder dialog, then the path is saved.
fn select_ugc_folder(prefs: &Prefs, cx: &mut App) {
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: None,
    });
    let prefs = prefs.clone();
    cx.spawn(async move |cx| match receiver.await {
        Ok(Ok(Some(paths))) => {
            if let Some(path) = paths.first() {
                let path = path.to_string_lossy().into_owned();
                cx.update(|cx| prefs.set_string("userGeneratedContentPath", &path, cx));
            }
        }
        Ok(Err(error)) => {
            cx.update(|cx| toast(ToastKind::Error, error.to_string(), cx));
        }
        _ => {}
    })
    .detach();
}

/// `handleCropInstancePrintsChange` and `promptCropExistingPrints`.
fn set_crop_prints(env: &TabEnv, enabled: bool, window: &mut Window, cx: &mut App) {
    env.prefs.set_bool("cropInstancePrints", enabled, cx);
    if !enabled {
        return;
    }
    let env = env.clone();
    confirm(
        Confirm {
            details: String::new(),
            title: t("view.settings.modal.crop_existing_prints", cx).to_string(),
            description: t(
                "view.settings.modal.crop_already_saved_instance_prints_in_the_config",
                cx,
            )
            .to_string(),
            confirm_text: t("view.settings.modal.crop_prints", cx).to_string(),
            cancel_text: t("view.settings.modal.skip", cx).to_string(),
            destructive: false,
        },
        move |ok, _, cx| {
            if !ok {
                return;
            }
            let folder = vrcx_0_host_desktop::vrchat_paths::ugc_photo_location(ugc_path_override(
                &env.prefs, cx,
            ));
            run_backend(
                &env,
                move |host| {
                    host.media()
                        .crop_all_prints(&folder)
                        .map_err(|e| e.to_string())
                },
                |result, cx| match result {
                    Ok(()) => {
                        revisions::bump(Topic::Screenshots, cx);
                        toast(
                            ToastKind::Success,
                            t("view.settings.label.existing_saved_prints_cropped", cx),
                            cx,
                        )
                    }
                    Err(error) => toast(
                        ToastKind::Error,
                        if error.is_empty() {
                            t("view.settings.toast.failed_to_crop_existing_prints", cx).to_string()
                        } else {
                            error
                        },
                        cx,
                    ),
                },
                cx,
            );
        },
        window,
        cx,
    );
}

fn outline_button(id: &'static str, label: impl Into<gpui::SharedString>) -> Button {
    Button::new(id, label)
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
}

impl Render for MediaTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = &self.prefs;
        let k = |suffix: &str, cx: &App| t(&format!("{HEADER}.{suffix}"), cx);

        // ---- Screenshots
        let delete_env = self.env.clone();
        let delete_row = Row::new(
            prefs,
            Some("media.screenshots.delete-metadata"),
            k("delete_all_screenshot_metadata.button", cx),
        )
        .control(
            Button::new(
                "media-delete-metadata",
                k("delete_all_screenshot_metadata.button", cx),
            )
            .variant(ButtonVariant::Destructive)
            .on_click(move |_, window, cx| delete_all_metadata(&delete_env, window, cx)),
        );
        let screenshots = card("media.screenshots", k("screenshot_helper.header", cx), cx)
            .description(k("screenshot_helper.description", cx))
            .row(
                switch_row(
                    prefs,
                    "media.screenshots.helper",
                    k("screenshot_helper.enable", cx),
                    "screenshotHelper",
                    cx,
                )
                .description(k("screenshot_helper.description_tooltip", cx)),
            )
            .row(
                switch_row(
                    prefs,
                    "media.screenshots.modify-filename",
                    k("screenshot_helper.modify_filename", cx),
                    "screenshotHelperModifyFilename",
                    cx,
                )
                .description(k("screenshot_helper.modify_filename_tooltip", cx)),
            )
            .row(switch_row(
                prefs,
                "media.screenshots.copy-to-clipboard",
                k("screenshot_helper.copy_to_clipboard", cx),
                "screenshotHelperCopyToClipboard",
                cx,
            ))
            .row(delete_row)
            .into_any_element();

        // ---- User content
        let open_prefs = prefs.clone();
        let select_prefs = prefs.clone();
        let reset_prefs = prefs.clone();
        let has_override = !prefs.string("userGeneratedContentPath", cx).is_empty();
        let mut buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(
                outline_button("media-ugc-open", k("user_content.folder", cx))
                    .on_click(move |_, _, cx| open_ugc_folder(&open_prefs, cx)),
            )
            .child(
                outline_button("media-ugc-set", k("user_content.set_folder", cx))
                    .on_click(move |_, _, cx| select_ugc_folder(&select_prefs, cx)),
            );
        if has_override {
            buttons = buttons.child(
                outline_button("media-ugc-reset", k("user_content.reset_override", cx)).on_click(
                    move |_, _, cx| reset_prefs.set_string("userGeneratedContentPath", "", cx),
                ),
            );
        }
        let user_content = card("media.user-content", k("user_content.header", cx), cx)
            .description(k("user_content.description", cx))
            .child(buttons)
            .into_any_element();

        // ---- Prints
        let crop_env = self.env.clone();
        let crop_checked = prefs.bool("cropInstancePrints", cx);
        let limit_input = self.limit.clone();
        let limit_prefs = prefs.clone();
        let limit_default = default_int("autoDeletePrintsLimit");
        let prints = card(
            "media.prints",
            k("save_instance_prints_to_file.header", cx),
            cx,
        )
        .description(k("save_instance_prints_to_file.header_tooltip", cx))
        .row(switch_row(
            prefs,
            "media.prints.save",
            k("save_instance_prints_to_file.description", cx),
            "saveInstancePrints",
            cx,
        ))
        .row(switch_row_with(
            prefs,
            "media.prints.crop",
            k("save_instance_prints_to_file.crop", cx),
            crop_checked,
            move |value, window, cx| set_crop_prints(&crop_env, value, window, cx),
        ))
        .row(
            switch_row(
                prefs,
                "media.prints.auto-delete",
                k("auto_delete_prints.enable", cx),
                "autoDeleteOldPrints",
                cx,
            )
            .description(k("auto_delete_prints.description", cx)),
        )
        .row(
            fields::number_row(
                prefs,
                Some("media.prints.auto-delete-limit"),
                k("auto_delete_prints.limit", cx),
                &self.limit,
                LIMIT_MIN as f64,
                LIMIT_MAX as f64,
                1.,
            )
            .description(k("auto_delete_prints.limit_description", cx))
            .on_reset(move |window, cx| {
                limit_prefs.set_int("autoDeletePrintsLimit", limit_default, cx);
                limit_input.update(cx, |input, cx| {
                    input.set_value(limit_default.to_string(), window, cx)
                });
            }),
        )
        .into_any_element();

        // ---- Stickers and emoji
        let stickers = card(
            "media.stickers",
            k("save_instance_stickers_to_file.header", cx),
            cx,
        )
        .row(switch_row(
            prefs,
            "media.stickers.save",
            k("save_instance_stickers_to_file.description", cx),
            "saveInstanceStickers",
            cx,
        ))
        .into_any_element();
        let emoji = card(
            "media.emoji",
            k("save_instance_emoji_to_file.header", cx),
            cx,
        )
        .description(k("save_instance_prints_to_file.header_tooltip", cx))
        .row(switch_row(
            prefs,
            "media.emoji.save",
            k("save_instance_emoji_to_file.description", cx),
            "saveInstanceEmoji",
            cx,
        ))
        .into_any_element();

        let children: Vec<AnyElement> = vec![screenshots, user_content, prints, stickers, emoji];
        tab_page("settings-media", children)
    }
}
