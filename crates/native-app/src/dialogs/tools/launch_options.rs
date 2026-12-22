//! The launch options (`LaunchOptionsDialog.tsx`): the arguments VRChat
//! starts with (`launchArguments`) and an optional path to its
//! `launch.exe` (`vrcLaunchPathOverride`), both config values.
//!
//! The values are written only by Save (and the `null` path clean-up on
//! open, as the TSX does).

use gpui::{
    div, prelude::*, AnyElement, App, Context, Entity, PathPromptOptions, SharedString, Window,
};
use gpui_component::input::{InputState, TextareaState};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::{field, label};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::{input_state, text_area, TextInput};
use vrcx_0_native_kit::layout::user_facing_error;
use vrcx_0_native_kit::panels::ToastKind;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, text, theme};

use super::super::chrome::{footer, header, width_3xl};
use super::super::host;
use crate::entity::actions::toast;
use crate::session::Session;

const DIALOG: &str = "tools-launch-options";
/// `links.vrchatDocsLaunchOptions`.
const VRCHAT_DOCS: &str = "https://docs.vrchat.com/docs/launch-options";
const UNITY_MANUAL: &str = "https://docs.unity3d.com/Manual/CommandLineArguments.html";

/// `String(launchArguments).replace(/\s+/g, ' ').trim()`.
fn normalize_arguments(arguments: &str) -> String {
    arguments.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The save's check: an `.exe` override must be a `launch.exe`.
fn is_invalid_launch_path(path: &str) -> bool {
    !path.is_empty() && path.ends_with(".exe") && !path.ends_with("launch.exe")
}

/// `message.launch.invalid_path` with the launcher's name. The locale files
/// write it `{{file}}`, which the kit's `{name}` interpolation does not fill.
fn invalid_path_message(template: &str) -> String {
    template.replace("{{file}}", "launch.exe")
}

/// The stored path as the field shows it: the legacy `'null'` is empty.
fn loaded_path(stored: &str) -> &str {
    if stored.is_empty() || stored == "null" {
        ""
    } else {
        stored
    }
}

struct LaunchDialog {
    session: Entity<Session>,
    arguments: Entity<TextareaState>,
    path: Entity<InputState>,
    loading: bool,
    /// `active`: a closed dialog ignores its load.
    open: bool,
}

/// Opens the dialog and reads the two values.
pub fn open(session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let arguments = cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder("e.g. --fps=144 --enable-sdk-log-levels")
            .auto_grow(3, 8)
    });
    // JSX writes the attribute's backslashes as they are.
    let path = input_state(
        r"C:\\Program Files (x86)\\Steam\\steamapps\\common\\VRChat\\launch.exe",
        "",
        window,
        cx,
    );
    let dialog = cx.new(|_| LaunchDialog {
        session: session.clone(),
        arguments,
        path,
        loading: false,
        open: true,
    });
    let footer_dialog = dialog.clone();
    let close_dialog = dialog.clone();
    let mut spec =
        host::DialogSpec::popover(width_3xl).footer(move |_, cx| footer_bar(&footer_dialog, cx));
    spec.on_close = Some(Box::new(move |_, cx| {
        close_dialog.update(cx, |d, _| d.open = false);
    }));
    host::open(DIALOG, dialog.clone(), spec, window, cx);
    load(&dialog, window, cx);
}

/// The open effect: `getString('launchArguments')` and
/// `getString('vrcLaunchPathOverride')`.
fn load(dialog: &Entity<LaunchDialog>, window: &mut Window, cx: &mut App) {
    let Some(backend) = dialog.read(cx).session.read(cx).backend.clone() else {
        return;
    };
    dialog.update(cx, |d, cx| {
        d.loading = true;
        cx.notify();
    });
    let (dialog, handle) = (dialog.clone(), window.window_handle());
    cx.spawn(async move |cx| {
        let values = backend
            .call(|h| {
                (
                    h.config_string("launchArguments", ""),
                    h.config_string("vrcLaunchPathOverride", ""),
                )
            })
            .await;
        cx.update(|cx| {
            if !dialog.read(cx).open {
                return;
            }
            match values {
                Some((arguments, stored_path)) => {
                    let _ = handle.update(cx, |_, window, cx| {
                        let d = dialog.read(cx);
                        let (arguments_state, path_state) = (d.arguments.clone(), d.path.clone());
                        let path = loaded_path(&stored_path).to_string();
                        arguments_state.update(cx, |s, cx| s.set_value(arguments, window, cx));
                        path_state.update(cx, |s, cx| s.set_value(path, window, cx));
                    });
                    if stored_path == "null" {
                        let session = dialog.read(cx).session.clone();
                        session.update(cx, |s, cx| {
                            s.set_config(vec![("vrcLaunchPathOverride", String::new())], cx)
                        });
                    }
                }
                None => {
                    let fallback = t(
                        "host.system_dialogs.toast.failed_to_load_launch_options",
                        cx,
                    );
                    toast(ToastKind::Error, user_facing_error("", &fallback), cx);
                }
            }
            dialog.update(cx, |d, cx| {
                d.loading = false;
                cx.notify();
            });
        });
    })
    .detach();
}

/// `handleSave`.
fn save(dialog: &Entity<LaunchDialog>, window: &mut Window, cx: &mut App) {
    let (session, arguments_state, path_state) = {
        let d = dialog.read(cx);
        (d.session.clone(), d.arguments.clone(), d.path.clone())
    };
    let normalized = normalize_arguments(arguments_state.read(cx).value().as_ref());
    let path = path_state.read(cx).value().to_string();
    if is_invalid_launch_path(&path) {
        let message = invalid_path_message(&t("message.launch.invalid_path", cx));
        return toast(ToastKind::Error, message, cx);
    }
    session.update(cx, |s, cx| {
        s.set_config_or(
            vec![
                ("launchArguments", normalized.clone()),
                ("vrcLaunchPathOverride", path),
            ],
            "host.system_dialogs.toast.failed_to_save_launch_options",
            cx,
        );
    });
    arguments_state.update(cx, |s, cx| s.set_value(normalized, window, cx));
    toast(
        ToastKind::Success,
        t("dialog.system.success.updated_launch_options", cx),
        cx,
    );
    host::close(DIALOG, window, cx);
}

/// `handleBrowseLaunchPath`: a file dialog, then the field holds the path.
/// (The `.exe` filter of the web's dialog has no counterpart here.)
fn browse(dialog: &Entity<LaunchDialog>, window: &mut Window, cx: &mut App) {
    let path_state = dialog.read(cx).path.clone();
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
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
                        path_state.update(cx, |s, cx| s.set_value(path, window, cx));
                    });
                });
            }
        }
        Ok(Err(error)) => cx.update(|cx| {
            let fallback = t(
                "host.system_dialogs.toast.failed_to_load_launch_options",
                cx,
            );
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

fn footer_bar(dialog: &Entity<LaunchDialog>, cx: &App) -> AnyElement {
    let loading = dialog.read(cx).loading;
    let save_dialog = dialog.clone();
    footer(
        vec![
            Button::new(
                "launch-options-vrchat-docs",
                t("dialog.launch_options.vrchat_docs", cx),
            )
            .variant(ButtonVariant::Outline)
            .icon("external-link")
            .on_click(|_, _, cx| cx.open_url(VRCHAT_DOCS))
            .into_any_element(),
            Button::new(
                "launch-options-unity-manual",
                t("dialog.launch_options.unity_manual", cx),
            )
            .variant(ButtonVariant::Outline)
            .icon("external-link")
            .on_click(|_, _, cx| cx.open_url(UNITY_MANUAL))
            .into_any_element(),
            Button::new("launch-options-save", t("dialog.launch_options.save", cx))
                .icon("save")
                .disabled(loading)
                .on_click(move |_, window, cx| save(&save_dialog, window, cx))
                .into_any_element(),
        ],
        cx,
    )
}

impl Render for LaunchDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let description: SharedString = format!(
            "{} {}",
            t("dialog.launch_options.description", cx),
            t("dialog.launch_options.example", cx)
        )
        .into();
        let hints = [
            "dialog.system.label.fps_144",
            "dialog.system.action.enable_debug_gui",
            "dialog.system.action.enable_sdk_log_levels",
            "dialog.system.action.enable_udon_debug_logging",
        ];
        // `bg-muted/30 text-muted-foreground rounded-md border p-3 text-xs`.
        let hint_box = div()
            .rounded(radius_md())
            .border_1()
            .border_color(p.get("border"))
            .bg(p.alpha("muted", 30.))
            .p(px(12.))
            .text_size(px(text::XS))
            .line_height(px(text::XS_LINE))
            .text_color(p.get("muted-foreground"))
            .children(hints.map(|key| div().child(t(key, cx))));
        let browse_this = this;
        let browse_button = Button::new(
            "launch-options-browse",
            t("dialog.screenshot_metadata.browse", cx),
        )
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::Xs)
        .icon("folder-open")
        .text_color(p.get("muted-foreground"))
        .on_click(move |_, window, cx| browse(&browse_this, window, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header(
                t("dialog.launch_options.header", cx),
                description,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(hint_box)
                    .child(
                        field()
                            .child(label(t("dialog.launch_options.header", cx), cx))
                            .child(text_area(&self.arguments, window, cx)),
                    )
                    .child(
                        field()
                            .child(label(t("dialog.launch_options.path_override", cx), cx))
                            .child(TextInput::new(&self.path).suffix(browse_button)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_path_names_the_launcher() {
        assert_eq!(
            invalid_path_message("Please select {{file}} or its folder."),
            "Please select launch.exe or its folder."
        );
    }

    #[test]
    fn arguments_collapse_whitespace_and_trim() {
        assert_eq!(
            normalize_arguments("  --fps=144 \n\t --enable-debug-gui  "),
            "--fps=144 --enable-debug-gui"
        );
        assert_eq!(normalize_arguments("   "), "");
    }

    #[test]
    fn an_exe_override_must_be_launch_exe() {
        assert!(!is_invalid_launch_path(""));
        assert!(!is_invalid_launch_path(r"C:\Steam\VRChat\launch.exe"));
        assert!(is_invalid_launch_path(r"C:\Steam\VRChat\VRChat.exe"));
        // A folder (no `.exe`) is accepted.
        assert!(!is_invalid_launch_path(r"C:\Steam\VRChat"));
    }

    #[test]
    fn the_legacy_null_path_loads_empty() {
        assert_eq!(loaded_path("null"), "");
        assert_eq!(loaded_path(""), "");
        assert_eq!(loaded_path(r"C:\x\launch.exe"), r"C:\x\launch.exe");
    }
}
