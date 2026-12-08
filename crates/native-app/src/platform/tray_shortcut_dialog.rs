//! `TrayShortcutRecorder` (`TrayShortcutSetting.tsx`): the dialog that
//! records the global show / hide shortcut.
//!
//! The web app listens to `keydown` on a read-only input and the host's
//! `trayShortcutRecorded` event. Here the keys never reach GPUI while
//! recording: the host's low-level keyboard hook catches them (the
//! hot key of the current binding must not fire meanwhile) and
//! [`tray_shortcut::take_recorded`] hands the last one over, polled every
//! 100 ms while the dialog is open. Recording only runs while the main
//! window has focus (`window.addEventListener('focus' / 'blur')`).

use std::rc::Rc;
use std::time::Duration;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, Render, Window};
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::forms::field_description;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_md, radius_xl, text, theme};
use vrcx_0_runtime_host_desktop::tray_shortcut::{
    TrayShortcutBinding, TrayShortcutError, TrayShortcutUpdate,
};

use super::{tray_shortcut, window_control};
use crate::dialogs::host;
use crate::session::Session;

const DIALOG: &str = "tray-shortcut";
const POLL: Duration = Duration::from_millis(100);

/// `trayShortcutError` -> the `shortcuts.tray.error.*` key.
pub fn error_key(error: TrayShortcutError) -> &'static str {
    match error {
        TrayShortcutError::InUse => "shortcuts.tray.error.inUse",
        TrayShortcutError::Invalid => "shortcuts.tray.error.invalid",
        TrayShortcutError::Reserved => "shortcuts.tray.error.reserved",
        TrayShortcutError::Unavailable => "shortcuts.tray.error.unavailable",
        TrayShortcutError::Unsupported => "shortcuts.tray.error.unsupported",
    }
}

/// `sm:max-w-md` inside the viewport's `calc(100% - 2rem)`.
fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    448f32.min(f32::from(viewport.width) - 32.)
}

struct Recorder {
    session: Entity<Session>,
    binding: Option<TrayShortcutBinding>,
    /// `recordingReady`.
    ready: bool,
    /// `recordingFailed`.
    failed: bool,
    checking: bool,
    error: Option<TrayShortcutError>,
    pending: bool,
    /// Bumped by every key and when the dialog closes: a check that
    /// finishes for an older binding is dropped.
    generation: u64,
    open: bool,
    /// Runs after a save (the settings tab refreshes).
    on_saved: Rc<dyn Fn(&mut App)>,
}

/// Opens the dialog (`setEditing(true)`).
pub fn open(
    session: &Entity<Session>,
    initial: Option<TrayShortcutBinding>,
    on_saved: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let handle = window.window_handle();
    let recorder = cx.new(|_| Recorder {
        session: session.clone(),
        binding: initial.clone(),
        ready: false,
        failed: false,
        checking: false,
        error: None,
        pending: false,
        generation: 0,
        open: true,
        on_saved: Rc::new(on_saved),
    });
    let footer_recorder = recorder.clone();
    let close_recorder = recorder.clone();
    let mut spec =
        host::DialogSpec::popover(dialog_width).footer(move |_, cx| footer(&footer_recorder, cx));
    // The cleanup of the effect: stop the hook, stop the poll.
    spec.on_close = Some(Box::new(move |_, cx| {
        close_recorder.update(cx, |r, _| {
            r.open = false;
            r.generation += 1;
        });
        if let Err(error) = tray_shortcut::set_recording(false) {
            tracing::warn!("Failed to stop tray shortcut recording: {error}");
        }
    }));
    host::open(DIALOG, recorder.clone(), spec, window, cx);
    if let Some(binding) = initial {
        check(&recorder, binding, cx);
    }
    poll(&recorder, handle, cx);
}

/// The effect's `trayShortcutRecorded` subscription and the focus / blur
/// listeners.
fn poll(recorder: &Entity<Recorder>, _handle: gpui::AnyWindowHandle, cx: &mut App) {
    let recorder = recorder.clone();
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(POLL).await;
        let alive = cx.update(|cx| {
            if !recorder.read(cx).open {
                return false;
            }
            if recorder.read(cx).pending {
                return true;
            }
            let focused = window_control::is_focused();
            let (ready, failed) = {
                let r = recorder.read(cx);
                (r.ready, r.failed)
            };
            if focused && !ready && !failed {
                // `resumeRecording`.
                let active = tray_shortcut::set_recording(true);
                recorder.update(cx, |r, cx| {
                    match active {
                        Ok(active) => {
                            r.ready = active;
                            r.failed = !active;
                        }
                        Err(_) => {
                            r.ready = false;
                            r.failed = true;
                        }
                    }
                    cx.notify();
                });
            } else if !focused && ready {
                // `pauseRecording`.
                let _ = tray_shortcut::set_recording(false);
                recorder.update(cx, |r, cx| {
                    r.ready = false;
                    cx.notify();
                });
            }
            if let Some(key) = tray_shortcut::take_recorded() {
                recorder.update(cx, |r, cx| {
                    r.binding = Some(key.clone());
                    r.generation += 1;
                    cx.notify();
                });
                check(&recorder, key, cx);
            }
            true
        });
        if !alive {
            break;
        }
    })
    .detach();
}

/// `checkTrayShortcut` for the recorded binding.
fn check(recorder: &Entity<Recorder>, binding: TrayShortcutBinding, cx: &mut App) {
    let generation = recorder.update(cx, |r, cx| {
        r.generation += 1;
        r.checking = true;
        r.error = None;
        cx.notify();
        r.generation
    });
    let recorder = recorder.clone();
    cx.spawn(async move |cx| {
        let failure = cx
            .background_executor()
            .spawn(async move { tray_shortcut::check(&binding) })
            .await;
        cx.update(|cx| {
            recorder.update(cx, |r, cx| {
                if r.generation == generation {
                    r.checking = false;
                    r.error = failure;
                    cx.notify();
                }
            });
        });
    })
    .detach();
}

/// `save(binding)`: registers and stores the shortcut, closing the dialog
/// when it worked.
fn save(recorder: &Entity<Recorder>, window: &mut Window, cx: &mut App) {
    let (binding, backend) = {
        let r = recorder.read(cx);
        (r.binding.clone(), r.session.read(cx).backend.clone())
    };
    let (Some(binding), Some(backend)) = (binding, backend) else {
        return;
    };
    recorder.update(cx, |r, cx| {
        r.pending = true;
        r.error = None;
        cx.notify();
    });
    let recorder = recorder.clone();
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let update = cx
            .background_executor()
            .spawn(async move { tray_shortcut::configure(Some(binding), &backend) })
            .await;
        cx.update(|cx| {
            let on_saved = recorder.read(cx).on_saved.clone();
            match update {
                TrayShortcutUpdate::Saved { .. } => {
                    recorder.update(cx, |r, _| r.pending = false);
                    let _ = handle.update(cx, |_, window, cx| host::close(DIALOG, window, cx));
                    on_saved(cx);
                }
                TrayShortcutUpdate::Failed { error, .. } => {
                    recorder.update(cx, |r, cx| {
                        r.pending = false;
                        r.error = Some(error);
                        cx.notify();
                    });
                }
            }
        });
    })
    .detach();
}

fn footer(recorder: &Entity<Recorder>, cx: &App) -> AnyElement {
    let p = theme(cx).palette().clone();
    let (pending, can_save) = {
        let r = recorder.read(cx);
        (
            r.pending,
            !(r.pending
                || !r.ready
                || r.failed
                || r.binding.is_none()
                || r.checking
                || r.error.is_some()),
        )
    };
    let save_recorder = recorder.clone();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .mx(px(-16.))
        .mb(px(-16.))
        .p(px(16.))
        .border_t_1()
        .border_color(p.get("border"))
        .bg(p.alpha("muted", 50.))
        .rounded_b(radius_xl())
        .child(
            Button::new("tray-shortcut-cancel", t("common.actions.cancel", cx))
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .disabled(pending)
                .on_click(move |_, window, cx| host::close(DIALOG, window, cx)),
        )
        .child(
            Button::new("tray-shortcut-save", t("common.actions.save", cx))
                .size(ButtonSize::Sm)
                .disabled(!can_save)
                .on_click(move |_, window, cx| save(&save_recorder, window, cx)),
        )
        .into_any_element()
}

impl Render for Recorder {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let message = if self.failed {
            Some(t("shortcuts.tray.recording_failed", cx))
        } else {
            self.error.map(|error| t(error_key(error), cx))
        };
        let disabled = !self.ready || self.pending;
        let (shown, color) = match &self.binding {
            Some(binding) => (
                tray_shortcut::format_shortcut(binding).into(),
                p.get("foreground"),
            ),
            None => (t("shortcuts.tray.record", cx), p.get("muted-foreground")),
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
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(t("shortcuts.tray.configure", cx)),
                    )
                    .child(field_description(
                        t("shortcuts.tray.record_description", cx),
                        cx,
                    )),
            )
            // The read-only input: `h-8 rounded-lg border px-2.5`.
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(32.))
                    .px(px(10.))
                    .rounded(radius_md())
                    .border_1()
                    .border_color(if message.is_some() {
                        p.get("destructive")
                    } else {
                        p.get("input")
                    })
                    .when(disabled, |el| el.opacity(0.5))
                    .text_size(px(text::SM))
                    .text_color(color)
                    .child(shown),
            )
            .children(self.checking.then(|| {
                div()
                    .text_size(px(text::SM))
                    .text_color(p.get("muted-foreground"))
                    .child(t("shortcuts.tray.checking", cx))
            }))
            .children(message.map(|message| {
                div()
                    .text_size(px(text::SM))
                    .text_color(p.get("destructive"))
                    .child(message)
            }))
    }
}
