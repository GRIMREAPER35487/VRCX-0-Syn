//! The page's own sections: `ThemeSourceSelector.tsx`,
//! `AccentColorPicker.tsx` and `CustomCssSection.tsx`.

use gpui::{
    div, prelude::*, AnyElement, App, ClickEvent, Context, Div, FontWeight, Hsla, SharedString,
    Window,
};
use vrcx_0_native_kit::components::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Switch, ToggleGroup, ToggleGroupVariant,
};
use vrcx_0_native_kit::i18n::{t, t_with};
use vrcx_0_native_kit::input::{text_area, TextInput};
use vrcx_0_native_kit::page::{at_least, toolbar_segmented, SegmentOption};
use vrcx_0_native_kit::scale::px;
use vrcx_0_native_kit::theme::{radius_lg, text, theme};

use super::logic::{
    hex_value, normalize_custom_theme_color, ThemeSource, DEFAULT_CUSTOM_THEME_COLOR, THEME_COLORS,
    THEME_MODE_OPTIONS,
};
use super::ThemesPage;

/// A section's frame: `border-border/70 bg-card/NN rounded-lg border
/// px-3 py-2.5`.
pub(super) fn panel(background: f32, cx: &App) -> Div {
    let p = theme(cx).palette();
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .rounded(radius_lg())
        .border_1()
        .border_color(p.alpha("border", 70.))
        .bg(p.alpha("card", background))
        .px(px(12.))
        .py(px(10.))
}

/// `text-sm font-medium`.
pub(super) fn heading(label: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(text::SM))
        .line_height(px(text::SM_LINE))
        .font_weight(FontWeight::MEDIUM)
        .child(label.into())
}

/// `text-muted-foreground text-xs`.
pub(super) fn hint(label: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(px(text::XS))
        .line_height(px(text::XS_LINE))
        .text_color(theme(cx).palette().get("muted-foreground"))
        .child(label.into())
}

fn mode_label(mode: &str, cx: &App) -> SharedString {
    t(
        &format!("view.settings.appearance.appearance.theme_mode_{mode}"),
        cx,
    )
}

/// `ToolbarSegmented` over [`THEME_MODE_OPTIONS`].
pub(super) fn mode_switch(
    id: &'static str,
    current: &str,
    on_select: impl Fn(&'static str, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let options: Vec<SegmentOption> = THEME_MODE_OPTIONS
        .iter()
        .map(|mode| SegmentOption::new(mode_label(mode, cx)))
        .collect();
    let selected = THEME_MODE_OPTIONS.iter().position(|m| *m == current);
    toolbar_segmented(id, &options, selected, false, move |i, window, cx| {
        on_select(THEME_MODE_OPTIONS[i], window, cx)
    })
}

impl ThemesPage {
    // ------------------------------------------------------------ Source

    /// `ThemeSourceSelector`.
    pub(super) fn source_selector(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let visible = self.visible_source();
        let wide = at_least(1280., window);
        let page = cx.weak_entity();
        let labels = [
            t("view.themes.source.built_in", cx),
            t("view.themes.source.background", cx),
            t("view.themes.source.community", cx),
        ];
        let selected = match visible {
            ThemeSource::BuiltIn => 0,
            ThemeSource::Background => 1,
            ThemeSource::Community => 2,
        };
        let group = ToggleGroup::new("themes-source", labels)
            .variant(ToggleGroupVariant::Outline)
            .separators()
            .selected(Some(selected))
            .on_select({
                let page = page.clone();
                move |i, window, cx| {
                    let _ = page.update(cx, |p, cx| match i {
                        0 => p.select_built_in(window, cx),
                        1 => p.select_background(window, cx),
                        _ => p.select_community(window, cx),
                    });
                }
            });
        let badge = (self.override_css_length() > 0).then(|| {
            div().child(
                Badge::new(t("view.themes.summary.custom_css_on", cx))
                    .variant(BadgeVariant::Secondary),
            )
        });
        let header = div()
            .flex()
            .min_w_0()
            .gap(px(12.))
            .when(wide, |el| el.flex_row().items_center().justify_between())
            .when(!wide, |el| el.flex_col())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(4.))
                    .child(heading(t("view.themes.summary.header", cx)))
                    .children(badge),
            )
            .child(div().flex().flex_none().child(group));

        let built_in = (visible == ThemeSource::BuiltIn).then(|| {
            let p = theme(cx).palette().clone();
            let row = at_least(vrcx_0_native_kit::page::SM, window);
            div()
                .flex()
                .min_w_0()
                .gap(px(8.))
                .pt(px(8.))
                .border_t_1()
                .border_color(p.alpha("border", 70.))
                .when(row, |el| el.flex_row().items_center().justify_between())
                .when(!row, |el| el.flex_col())
                .child(hint(t("view.themes.source.built_in_description", cx), cx))
                .child(mode_switch(
                    "themes-mode",
                    &self.theme_mode,
                    {
                        let page = page.clone();
                        move |mode, window, cx| {
                            let _ = page.update(cx, |p, cx| p.update_theme_mode(mode, window, cx));
                        }
                    },
                    cx,
                ))
        });
        panel(70., cx)
            .gap(px(12.))
            .child(header)
            .children(built_in)
            .into_any_element()
    }

    // ------------------------------------------------------------ Accent

    /// `AccentColorPicker`.
    pub(super) fn accent_picker(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let controls = self.theme_controls_accent();
        let controlled = self.accent_controlled();
        let active_custom = normalize_custom_theme_color(&self.theme_color);
        let draft = self.hex.read(cx).value().to_string();
        let normalized = normalize_custom_theme_color(&draft);
        let invalid = normalized.is_none();
        let custom_value = normalized
            .clone()
            .or_else(|| active_custom.clone())
            .unwrap_or_else(|| DEFAULT_CUSTOM_THEME_COLOR.to_string());
        let page = cx.weak_entity();

        let name = self
            .projection
            .as_ref()
            .filter(|_| self.enabled())
            .and_then(|p| p.installed_theme.as_ref())
            .map(|theme| theme.theme_name.clone())
            .unwrap_or_default();
        let note = controls.then(|| {
            hint(
                if self.accent_override {
                    t("view.themes.accent.override_hint", cx)
                } else {
                    t_with(
                        "view.themes.accent.provided_by_theme",
                        &[("name", name)],
                        cx,
                    )
                },
                cx,
            )
        });
        let override_switch = controls.then(|| {
            let page = page.clone();
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .text_size(px(text::XS))
                .child(t("view.themes.accent.override_theme", cx))
                .child(
                    Switch::new("themes-accent-override", self.accent_override).on_change(
                        move |value, _, cx| {
                            let _ = page.update(cx, |p, cx| p.update_accent_override(value, cx));
                        },
                    ),
                )
        });

        let mut chips: Vec<AnyElement> = THEME_COLORS
            .iter()
            .map(|(key, swatch)| {
                let page = page.clone();
                let key = *key;
                accent_chip(
                    format!("themes-accent-{key}"),
                    self.theme_color == key,
                    controlled,
                    gpui::rgb(*swatch).into(),
                    t(&format!("view.settings.appearance.theme_color.{key}"), cx),
                    move |_, _, cx| {
                        let _ = page.update(cx, |p, cx| p.update_theme_color(key, cx));
                    },
                    cx,
                )
            })
            .collect();
        chips.push({
            let page = page.clone();
            let value = custom_value.clone();
            accent_chip(
                "themes-accent-custom".into(),
                active_custom.is_some(),
                controlled || invalid,
                hex_value(&custom_value)
                    .map_or_else(gpui::transparent_black, |v| gpui::rgb(v).into()),
                t("view.themes.accent.custom", cx),
                move |_, window, cx| {
                    let _ = page.update(cx, |p, cx| p.commit_custom_color(&value, window, cx));
                },
                cx,
            )
        });

        panel(60., cx)
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap(px(2.))
                            .child(heading(t("view.themes.accent.header", cx)))
                            .children(note),
                    )
                    .children(override_switch),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .children(chips)
                    .child(
                        div().w(px(112.)).flex_none().child(
                            TextInput::new(&self.hex)
                                .compact(28., text::SM, text::SM_LINE)
                                .disabled(controlled)
                                .invalid(invalid),
                        ),
                    ),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------ Custom CSS

    /// `CustomCssSection`.
    pub(super) fn custom_css_section(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let length = self.override_css_length();
        let open = self.css_open;
        let page = cx.weak_entity();
        let draft_empty = self.css.read(cx).value().trim().is_empty();
        let wide = at_least(vrcx_0_native_kit::page::SM, window);

        let title = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .text_size(px(text::SM))
            .font_weight(FontWeight::MEDIUM)
            .child(vrcx_0_native_kit::components::icon(
                "code",
                16.,
                theme(cx).palette().get("foreground"),
            ))
            .child(t("view.themes.custom_css.header", cx))
            .child(
                Badge::new(t(
                    if length > 0 {
                        "view.themes.custom_css.status_on"
                    } else {
                        "view.themes.custom_css.status_off"
                    },
                    cx,
                ))
                .variant(if length > 0 {
                    BadgeVariant::Default
                } else {
                    BadgeVariant::Secondary
                }),
            );
        let toggle = Button::new(
            "themes-css-toggle",
            t(
                if open {
                    "view.themes.custom_css.hide_editor"
                } else {
                    "view.themes.custom_css.edit"
                },
                cx,
            ),
        )
        .variant(ButtonVariant::Outline)
        .size(ButtonSize::Sm)
        .icon_end(if open { "chevron-up" } else { "chevron-down" })
        .on_click({
            let page = page.clone();
            move |_, _, cx| {
                let _ = page.update(cx, |p, cx| {
                    p.css_open = !p.css_open;
                    cx.notify();
                });
            }
        });

        let editor = open.then(|| {
            let p = theme(cx).palette().clone();
            let run = |f: fn(&mut ThemesPage, &mut Window, &mut Context<ThemesPage>)| {
                let page = page.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let _ = page.update(cx, |p, cx| f(p, window, cx));
                }
            };
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .mt(px(12.))
                .pt(px(12.))
                .border_t_1()
                .border_color(p.get("border"))
                .child(text_area(&self.css, window, cx))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            Button::new(
                                "themes-css-apply",
                                t("view.community_themes.action.apply_override", cx),
                            )
                            .size(ButtonSize::Sm)
                            .icon("palette")
                            .on_click(run(ThemesPage::save_override)),
                        )
                        .child(
                            Button::new(
                                "themes-css-disable",
                                t("view.community_themes.action.disable_override", cx),
                            )
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .icon("square")
                            .disabled(length == 0)
                            .on_click(run(ThemesPage::disable_override)),
                        )
                        .child(
                            Button::new(
                                "themes-css-clear",
                                t("view.community_themes.action.clear_override", cx),
                            )
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .icon("eraser")
                            .disabled(draft_empty)
                            .on_click(run(ThemesPage::clear_override)),
                        ),
                )
        });

        panel(50., cx)
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .gap(px(8.))
                    .when(wide, |el| el.flex_row().items_center().justify_between())
                    .when(!wide, |el| el.flex_col())
                    .child(title)
                    .child(div().flex().flex_none().child(toggle)),
            )
            .children(editor)
            .into_any_element()
    }
}

/// One accent button: `h-7`, the swatch dot and the label, filled when it
/// is the current colour.
#[allow(clippy::too_many_arguments)]
fn accent_chip(
    id: String,
    selected: bool,
    disabled: bool,
    swatch: Hsla,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let t = theme(cx);
    let p = t.palette();
    let dark = t.is_dark();
    let (bg, fg, border, hover) = if selected {
        (
            p.get("primary"),
            p.get("primary-foreground"),
            gpui::transparent_black(),
            p.alpha("primary", 80.),
        )
    } else {
        (
            if dark {
                p.get("input/30")
            } else {
                p.get("background")
            },
            p.get("foreground"),
            p.get("input"),
            if dark {
                p.get("input/50")
            } else {
                p.get("muted")
            },
        )
    };
    div()
        .id(SharedString::from(id))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .px(px(10.))
        .rounded(vrcx_0_native_kit::theme::radius_md())
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(px(text::SM))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(
            div()
                .size(px(10.))
                .flex_none()
                .rounded_full()
                .border_1()
                .border_color(p.alpha("foreground", 10.))
                .bg(swatch),
        )
        .child(label)
        .when(disabled, |el| el.opacity(0.5))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(on_click)
        })
        .into_any_element()
}
