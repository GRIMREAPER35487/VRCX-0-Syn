//! `CustomFontDialog.tsx` and `openCustomFontDialog` / `saveCustomFontFamily`
//! (`useSettingsPreferenceActions.ts`), `systemFontsService.ts`.
//!
//! Two sources, as in the TSX: installed fonts (an app font and an optional
//! fallback picked from the device's font list, `appListSystemFonts`) and a
//! typed CSS font stack. The list loads on a background thread and is kept
//! for the session; when the device reports none the installed tab is
//! disabled and a toast says so once. Saving stores the five keys and
//! applies the font at once ([`apply_prefs`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use gpui::{div, prelude::*, AnyElement, App, Context, Entity, SharedString, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use serde_json::json;
use vrcx_0_native_kit::components::{alert, AlertVariant, Button, ButtonVariant, Tabs};
use vrcx_0_native_kit::fonts::{self, FontPrefs};
use vrcx_0_native_kit::forms::{field_description, label};
use vrcx_0_native_kit::i18n::{current_locale, t};
use vrcx_0_native_kit::input::TextInput;
use vrcx_0_native_kit::panels::{Combobox, ComboboxState, ToastKind};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::{compose_custom_font, dialog_footer, dialog_header, is_valid_font_list, FONT_DIALOG};
use crate::dialogs::host;
use crate::entity::actions::toast;
use crate::settings::fields;
use crate::settings::state::Prefs;

/// `sm:max-w-2xl`.
fn dialog_width(viewport: gpui::Size<gpui::Pixels>) -> f32 {
    672f32.min(f32::from(viewport.width) - 32.)
}

/// Width of the fields: the dialog's `p-4` content box.
const FIELD_WIDTH: f32 = 640.;

// ------------------------------------------------- systemFontsService.ts

static SYSTEM_FONTS: Mutex<Option<Vec<String>>> = Mutex::new(None);
static WARNING_CONSUMED: AtomicBool = AtomicBool::new(false);

fn cached_fonts() -> Option<Vec<String>> {
    SYSTEM_FONTS.lock().ok().and_then(|cache| cache.clone())
}

/// `loadSystemFonts`: the installed families, cached for the session (an
/// empty answer is not cached, so a later open tries again).
fn load_system_fonts() -> Vec<String> {
    if let Some(fonts) = cached_fonts() {
        return fonts;
    }
    let fonts = vrcx_0_host_desktop::system_fonts::list_installed_font_families();
    if !fonts.is_empty() {
        if let Ok(mut cache) = SYSTEM_FONTS.lock() {
            *cache = Some(fonts.clone());
        }
    }
    fonts
}

/// `consumeSystemFontsUnavailableWarning`: true once, for an empty list.
fn consume_unavailable_warning(fonts: &[String]) -> bool {
    fonts.is_empty() && !WARNING_CONSUMED.swap(true, Ordering::Relaxed)
}

// ------------------------------------------------------ Applying the font

/// Applies the stored font preferences (`applyAppFontPreferences`): resolves
/// them against the fonts GPUI can draw with and sets the kit's UI font.
/// Call it after any write of the font keys and once at startup (the
/// preferences are loaded) and when the language changes (the CJK pack
/// follows the locale).
pub(crate) fn apply_prefs(prefs: &Prefs, cx: &mut App) {
    let family = prefs.string("appFontFamily", cx);
    let custom = prefs.string("customFontFamily", cx);
    let pack = prefs.string("appCjkFontPack", cx);
    let locale = current_locale(cx);
    fonts::apply(
        &FontPrefs {
            family: &family,
            custom_family: &custom,
            cjk_pack: &pack,
            locale,
        },
        cx,
    );
}

// ---------------------------------------------------------------- Dialog

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Installed,
    Css,
}

struct FontDialog {
    prefs: Prefs,
    mode: Mode,
    primary: String,
    secondary: String,
    /// The CSS stack field.
    over: Entity<InputState>,
    /// The installed families; `None` while they load.
    fonts: Option<Vec<String>>,
    primary_box: Option<Entity<ComboboxState>>,
    secondary_box: Option<Entity<ComboboxState>>,
    _subscription: Subscription,
}

impl FontDialog {
    fn over_text(&self, cx: &App) -> String {
        self.over.read(cx).value().trim().to_string()
    }

    /// `createEffectiveCustomFontDraft`: (primary, secondary, override).
    fn effective(&self, cx: &App) -> (String, String, String) {
        match self.mode {
            Mode::Css => (String::new(), String::new(), self.over_text(cx)),
            Mode::Installed => (
                self.primary.trim().to_string(),
                self.secondary.trim().to_string(),
                String::new(),
            ),
        }
    }

    /// `installedModeUnavailable`: no fonts detected and none chosen.
    fn installed_unavailable(&self) -> bool {
        self.fonts.as_ref().is_some_and(Vec::is_empty) && self.primary.trim().is_empty()
    }

    /// `saveDisabled`.
    fn save_disabled(&self, cx: &App) -> bool {
        let (primary, _, over) = self.effective(cx);
        match self.mode {
            Mode::Installed => primary.is_empty(),
            Mode::Css => over.is_empty(),
        }
    }

    /// A combobox of the installed families holding `value` (kept in the
    /// list even when not installed).
    fn make_box(
        fonts: &[String],
        value: &str,
        placeholder: SharedString,
        secondary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ComboboxState> {
        let mut items: Vec<SharedString> = fonts.iter().cloned().map(SharedString::from).collect();
        let value = value.trim();
        let selected = if value.is_empty() {
            None
        } else if let Some(ix) = items.iter().position(|i| i.as_ref() == value) {
            Some(ix)
        } else {
            items.insert(0, value.to_string().into());
            Some(0)
        };
        let this = cx.weak_entity();
        let names = items.clone();
        cx.new(|cx| {
            let mut state = ComboboxState::new(&placeholder, items, selected, window, cx);
            state.font_preview("Aa 中 あ 한");
            state.on_change(move |ix, _, cx| {
                let Some(name) = names.get(ix).map(|n| n.to_string()) else {
                    return;
                };
                let _ = this.update(cx, |d, cx| {
                    if secondary {
                        d.secondary = name;
                    } else {
                        d.primary = name;
                    }
                    cx.notify();
                });
            });
            state
        })
    }

    /// The list arrived: build the pickers, fall back to the CSS tab when
    /// nothing is installed, warn once.
    fn fonts_loaded(&mut self, fonts: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if !fonts.is_empty() {
            self.primary_box = Some(Self::make_box(
                &fonts,
                &self.primary,
                t(
                    "view.settings.appearance.appearance.font_family_custom_search_placeholder",
                    cx,
                ),
                false,
                window,
                cx,
            ));
            self.secondary_box = Some(Self::make_box(
                &fonts,
                &self.secondary,
                t(
                    "view.settings.appearance.appearance.font_family_custom_search_optional_placeholder",
                    cx,
                ),
                true,
                window,
                cx,
            ));
        }
        let warn = consume_unavailable_warning(&fonts);
        self.fonts = Some(fonts);
        if self.installed_unavailable() {
            self.mode = Mode::Css;
        }
        if warn {
            toast(
                ToastKind::Warning,
                t(
                    "view.settings.appearance.appearance.font_family_custom_detection_unavailable_toast",
                    cx,
                ),
                cx,
            );
        }
        cx.notify();
    }

    /// `saveCustomFontFamily`. Returns whether it saved (the caller closes).
    fn save(&mut self, cx: &mut App) -> bool {
        if self.save_disabled(cx) {
            return false;
        }
        let (primary, secondary, over) = self.effective(cx);
        let family = compose_custom_font(&primary, &secondary, &over);
        if !is_valid_font_list(&family) {
            toast(
                ToastKind::Error,
                t(
                    "view.settings.appearance.appearance.font_family_custom_invalid",
                    cx,
                ),
                cx,
            );
            return false;
        }
        self.prefs.set_many(
            vec![
                ("customFontPrimary", json!(primary), primary.clone()),
                ("customFontSecondary", json!(secondary), secondary.clone()),
                ("customFontOverride", json!(over), over.clone()),
                ("customFontFamily", json!(family), family.clone()),
                ("appFontFamily", json!("custom"), "custom".to_string()),
            ],
            cx,
        );
        apply_prefs(&self.prefs, cx);
        toast(ToastKind::Success, t("common.settings_saved", cx), cx);
        true
    }

    /// One `Field`: label and description over the control.
    fn field(
        title: SharedString,
        description: SharedString,
        control: AnyElement,
        cx: &App,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(label(title, cx))
                    .child(field_description(description, cx)),
            )
            .child(control)
            .into_any_element()
    }

    /// `FontFamilyCombobox`: the picker, or the skeleton while loading.
    fn font_field(
        &self,
        title_key: &str,
        description_key: &str,
        state: Option<&Entity<ComboboxState>>,
        id: &'static str,
        clear: Option<AnyElement>,
        cx: &App,
    ) -> AnyElement {
        let p = theme(cx).palette().clone();
        let control = match (self.fonts.as_ref(), state) {
            (Some(_), Some(state)) => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Combobox::new(id, state)
                        .width(if clear.is_some() {
                            FIELD_WIDTH - 40.
                        } else {
                            FIELD_WIDTH
                        })
                        .empty_text(t(
                            "view.settings.appearance.appearance.font_family_custom_no_results",
                            cx,
                        )),
                )
                .children(clear)
                .into_any_element(),
            // `Skeleton h-8 w-full`.
            _ => div()
                .w_full()
                .h(px(32.))
                .rounded(radius_lg())
                .bg(p.get("muted"))
                .into_any_element(),
        };
        Self::field(t(title_key, cx), t(description_key, cx), control, cx)
    }
}

impl Render for FontDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let unavailable = self.installed_unavailable();
        let no_detected = self.fonts.as_ref().is_some_and(Vec::is_empty);
        let this = cx.weak_entity();

        let tabs = Tabs::new(
            "settings-custom-font-mode",
            [
                t(
                    "view.settings.appearance.appearance.font_family_custom_mode_installed",
                    cx,
                ),
                t(
                    "view.settings.appearance.appearance.font_family_custom_mode_css",
                    cx,
                ),
            ],
        )
        .icons(["type", "code-xml"])
        .dimmed([unavailable, false])
        .selected(match self.mode {
            Mode::Installed => 0,
            Mode::Css => 1,
        })
        .on_select(move |ix, _, cx| {
            let _ = this.update(cx, |d, cx| {
                let next = if ix == 0 { Mode::Installed } else { Mode::Css };
                if next == Mode::Installed && d.installed_unavailable() {
                    return;
                }
                d.mode = next;
                cx.notify();
            });
        });

        let body: AnyElement = match self.mode {
            Mode::Installed => {
                let this = cx.weak_entity();
                let clear = (!self.secondary.trim().is_empty()).then(|| {
                    // `showClear`.
                    let secondary_box = self.secondary_box.clone();
                    Button::new("settings-custom-font-clear", "")
                        .icon("x")
                        .variant(ButtonVariant::Ghost)
                        .size(vrcx_0_native_kit::components::ButtonSize::IconSm)
                        .on_click(move |_, window, cx| {
                            let _ = this.update(cx, |d, cx| {
                                d.secondary.clear();
                                cx.notify();
                            });
                            if let Some(state) = &secondary_box {
                                state.update(cx, |s, cx| s.clear(window, cx));
                            }
                        })
                        .into_any_element()
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(self.font_field(
                        "view.settings.appearance.appearance.font_family_custom_primary",
                        "view.settings.appearance.appearance.font_family_custom_primary_description",
                        self.primary_box.as_ref(),
                        "settings-custom-font-primary",
                        None,
                        cx,
                    ))
                    .child(self.font_field(
                        "view.settings.appearance.appearance.font_family_custom_secondary",
                        "view.settings.appearance.appearance.font_family_custom_secondary_description",
                        self.secondary_box.as_ref(),
                        "settings-custom-font-secondary",
                        clear,
                        cx,
                    ))
                    .into_any_element()
            }
            Mode::Css => Self::field(
                t(
                    "view.settings.appearance.appearance.font_family_custom_override",
                    cx,
                ),
                t(
                    "view.settings.appearance.appearance.font_family_custom_override_description",
                    cx,
                ),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(TextInput::new(&self.over).width(FIELD_WIDTH))
                    .child(field_description(
                        t(
                            "view.settings.appearance.appearance.font_family_custom_override_hint",
                            cx,
                        ),
                        cx,
                    ))
                    .into_any_element(),
                cx,
            ),
        };

        // The preview: the effective stack, resolved like the app font.
        let (primary, secondary, over) = self.effective(cx);
        let stack = compose_custom_font(&primary, &secondary, &over);
        let available = cx.text_system().all_font_names();
        let names = if stack.is_empty() {
            vec!["system-ui".to_string()]
        } else {
            fonts::parse_css_font_list(&stack)
        };
        let (family, fallbacks) = fonts::resolve(&names, &available);
        let mut preview_font = gpui::font(family);
        if !fallbacks.is_empty() {
            preview_font.fallbacks = Some(gpui::FontFallbacks::from_fonts(fallbacks));
        }

        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(dialog_header(
                t(
                    "view.settings.appearance.appearance.font_family_custom_dialog_title",
                    cx,
                ),
                t(
                    "view.settings.appearance.appearance.font_family_custom_dialog_description",
                    cx,
                ),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(t(
                                "view.settings.appearance.appearance.font_family_custom_mode_label",
                                cx,
                            )),
                    )
                    .child(tabs),
            )
            .children(no_detected.then(|| {
                alert(
                    t(
                        "view.settings.appearance.appearance.font_family_custom_detection_unavailable_title",
                        cx,
                    ),
                    t(
                        "view.settings.appearance.appearance.font_family_custom_detection_unavailable",
                        cx,
                    ),
                    AlertVariant::Default,
                    cx,
                )
            }))
            .child(body)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(text::SM))
                            .line_height(px(text::SM_LINE))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(t(
                                "view.settings.appearance.appearance.font_family_custom_preview",
                                cx,
                            )),
                    )
                    // `bg-muted/30 rounded-lg border p-4`.
                    .child(
                        div()
                            .w_full()
                            .p(px(16.))
                            .rounded(radius_lg())
                            .border_1()
                            .border_color(p.get("border"))
                            .bg(p.alpha("muted", 30.))
                            .child(
                                div()
                                    .font(preview_font)
                                    .text_size(px(text::BASE))
                                    .line_height(px(text::BASE * 1.625))
                                    .child(t(
                                        "view.settings.appearance.appearance.font_family_custom_preview_sample",
                                        cx,
                                    )),
                            ),
                    ),
            )
    }
}

/// `openCustomFontDialog`: the draft comes from the stored keys
/// (`createCustomFontDraftFromPrefs`), the installed list loads behind it.
pub(super) fn open(prefs: &Prefs, window: &mut Window, cx: &mut App) {
    let prefs = prefs.clone();
    let mut primary = prefs.string("customFontPrimary", cx).trim().to_string();
    let mut secondary = prefs.string("customFontSecondary", cx).trim().to_string();
    let mut over = prefs.string("customFontOverride", cx).trim().to_string();
    let legacy = prefs.string("customFontFamily", cx).trim().to_string();
    if prefs.string("appFontFamily", cx) == "custom"
        && primary.is_empty()
        && secondary.is_empty()
        && over.is_empty()
        && !legacy.is_empty()
    {
        over = legacy;
    }
    primary.shrink_to_fit();
    secondary.shrink_to_fit();
    let cached = cached_fonts();
    let dialog = cx.new(|cx| {
        let over_state = fields::text_state(
            &t(
                "view.settings.appearance.appearance.font_family_custom_override_placeholder",
                cx,
            ),
            &over,
            window,
            cx,
        );
        // Typing redraws the preview; Enter saves (the field's `onKeyDown`).
        let subscription = cx.subscribe_in(
            &over_state,
            window,
            |this: &mut FontDialog, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } if this.mode == Mode::Css && this.save(cx) => {
                    host::close(FONT_DIALOG, window, cx);
                }
                _ => {}
            },
        );
        FontDialog {
            prefs: prefs.clone(),
            mode: if over.is_empty() {
                Mode::Installed
            } else {
                Mode::Css
            },
            primary,
            secondary,
            over: over_state,
            fonts: None,
            primary_box: None,
            secondary_box: None,
            _subscription: subscription,
        }
    });

    // The list: from the session cache at once, else from a worker.
    match cached {
        Some(fonts) => {
            dialog.update(cx, |d, cx| d.fonts_loaded(fonts, window, cx));
        }
        None => {
            let load = cx.background_spawn(async move { load_system_fonts() });
            let target = dialog.downgrade();
            window
                .spawn(cx, async move |cx| {
                    let fonts = load.await;
                    let _ = cx.update(|window, cx| {
                        let _ = target.update(cx, |d, cx| d.fonts_loaded(fonts, window, cx));
                    });
                })
                .detach();
        }
    }

    let footer_dialog = dialog.clone();
    host::open(
        FONT_DIALOG,
        dialog,
        host::DialogSpec::popover(dialog_width).footer(move |_, cx| {
            let disabled = footer_dialog.read(cx).save_disabled(cx);
            let dialog = footer_dialog.clone();
            dialog_footer(
                vec![
                    Button::new("font-cancel", t("dialog.alertdialog.cancel", cx))
                        .variant(ButtonVariant::Outline)
                        .on_click(|_, window, cx| host::close(FONT_DIALOG, window, cx))
                        .into_any_element(),
                    Button::new("font-save", t("common.actions.save", cx))
                        .disabled(disabled)
                        .on_click(move |_, window, cx| {
                            let saved = dialog.update(cx, |d, cx| d.save(cx));
                            if saved {
                                host::close(FONT_DIALOG, window, cx);
                            }
                        })
                        .into_any_element(),
                ],
                cx,
            )
        }),
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unavailable_warning_fires_once_and_only_for_an_empty_list() {
        assert!(!consume_unavailable_warning(&["Arial".to_string()]));
        assert!(consume_unavailable_warning(&[]));
        assert!(!consume_unavailable_warning(&[]));
    }
}
