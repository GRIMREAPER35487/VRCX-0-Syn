//! `UserProfileBackgroundPicker`: the Background tab. The default tile, a
//! two-colour gradient (its editor opens from the tile) and the texture
//! tiles; a click sends the background through `Decorations::update_background`.

use gpui::{
    div, linear_gradient, prelude::*, AnyElement, App, Context, Entity, SharedString, Subscription,
    Window,
};
use gpui_component::input::InputState;
use vrcx_0_native_kit::components::{Button, ButtonSize, ButtonVariant};
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::input::input_state;
use vrcx_0_native_kit::scale::{css, px};
use vrcx_0_native_kit::theme::{radius_lg, theme};
use vrcx_0_native_kit::tile::{SelectableTile, TilePreview};

use super::colors::{color_field, field_color};
use super::decorations::Decorations;
use super::model::{
    gradient_colors, gradient_update, texture_available, texture_image_url, texture_label,
    texture_requires_vrc_plus, TEXTURES,
};
use crate::entity::user::hex;
use crate::gallery::model::is_vrc_plus;
use crate::session::Session;

const DEFAULT_PENDING_KEY: &str = "background-default";
const GRADIENT_PENDING_KEY: &str = "background-gradient";

pub(super) struct BackgroundPicker {
    session: Entity<Session>,
    decorations: Entity<Decorations>,
    top: Entity<InputState>,
    bottom: Entity<InputState>,
    /// `showGradientEditor`.
    show_editor: bool,
    /// The saved background the inputs and editor were last set from.
    saved: Saved,
    _subs: Vec<Subscription>,
}

impl BackgroundPicker {
    pub fn new(
        session: Entity<Session>,
        decorations: Entity<Decorations>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let profile = session.read(cx).current_user.clone();
        let saved = Saved::of(&profile);
        let top = input_state("#rrggbb", &saved.top, window, cx);
        let bottom = input_state("#rrggbb", &saved.bottom, window, cx);
        let show_editor = saved.kind == "gradient";
        let subs = vec![
            // The appearance profile can arrive after the tab is built.
            cx.observe_in(&session, window, |this, session, window, cx| {
                this.follow_saved(&session, window, cx);
                cx.notify();
            }),
            cx.observe(&decorations, |_, _, cx| cx.notify()),
            cx.observe(&top, |_, _, cx| cx.notify()),
            cx.observe(&bottom, |_, _, cx| cx.notify()),
        ];
        Self {
            session,
            decorations,
            top,
            bottom,
            show_editor,
            saved,
            _subs: subs,
        }
    }

    /// Takes a changed saved background; other session changes keep what is
    /// typed.
    fn follow_saved(
        &mut self,
        session: &Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = Saved::of(&session.read(cx).current_user);
        if next == self.saved {
            return;
        }
        let (top, bottom) = (next.top.clone(), next.bottom.clone());
        self.top.update(cx, |s, cx| s.set_value(top, window, cx));
        self.bottom
            .update(cx, |s, cx| s.set_value(bottom, window, cx));
        self.show_editor = next.kind == "gradient";
        self.saved = next;
    }
}

/// The background saved on the profile.
#[derive(Debug, PartialEq)]
struct Saved {
    top: String,
    bottom: String,
    kind: String,
}

impl Saved {
    fn of(profile: &serde_json::Value) -> Self {
        let (top, bottom) = gradient_colors(profile);
        Self {
            top,
            bottom,
            kind: background_type(profile),
        }
    }
}

fn background_type(profile: &serde_json::Value) -> String {
    profile
        .get("backgroundType")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("default")
        .to_string()
}

impl Render for BackgroundPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme(cx).palette().clone();
        let this = cx.entity();
        let profile = self.session.read(cx).current_user.clone();
        let vrc_plus = is_vrc_plus(&profile)
            || profile
                .get("hasVrcPlus")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
        let kind = background_type(&profile);
        let texture_id = profile
            .get("backgroundTextureId")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string();
        let (current_top, current_bottom) = gradient_colors(&profile);
        let pending = self.decorations.read(cx).pending.clone();
        let busy = !pending.is_empty();
        let wide = css(window.viewport_size().width) >= 640.;
        let columns = if wide { 3 } else { 2 };
        let aspect = 16. / 9.;

        let draft_top = field_color(&self.top, cx);
        let draft_bottom = field_color(&self.bottom, cx);
        let top_hsla = hex(draft_top.as_deref().unwrap_or(&current_top));
        let bottom_hsla = hex(draft_bottom.as_deref().unwrap_or(&current_bottom));

        let mut tiles: Vec<AnyElement> = Vec::new();

        let default_target = self.decorations.clone();
        let editor_target = this.clone();
        tiles.push(
            SelectableTile::new(
                "profile-background-default",
                t("dialog.gallery_select.none", cx),
                TilePreview::Icon("ban".into()),
            )
            .aspect(aspect)
            .current(kind == "default")
            .busy(pending == DEFAULT_PENDING_KEY)
            .inert(busy || kind == "default")
            .on_click(move |_, cx| {
                editor_target.update(cx, |d, cx| {
                    d.show_editor = false;
                    cx.notify();
                });
                default_target.update(cx, |d, cx| {
                    d.update_background(
                        DEFAULT_PENDING_KEY.to_string(),
                        serde_json::json!({ "backgroundType": "default" }),
                        cx,
                    )
                })
            })
            .into_any_element(),
        );

        let gradient_target = this.clone();
        tiles.push(
            SelectableTile::new(
                "profile-background-gradient",
                t("dialog.inventory.background_gradient", cx),
                TilePreview::Empty {
                    fallback_icon: false,
                },
            )
            .show_label(true)
            .aspect(aspect)
            .surface(move |surface| match (top_hsla, bottom_hsla) {
                (Some(top), Some(bottom)) => surface.bg(linear_gradient(
                    180.,
                    gpui::linear_color_stop(top, 0.),
                    gpui::linear_color_stop(bottom, 1.),
                )),
                _ => surface,
            })
            .current(kind == "gradient")
            .busy(pending == GRADIENT_PENDING_KEY)
            .inert(busy)
            .on_click(move |_, cx| {
                gradient_target.update(cx, |d, cx| {
                    d.show_editor = true;
                    cx.notify();
                })
            })
            .into_any_element(),
        );

        let hint = t("dialog.inventory.requires_vrc_plus", cx);
        for (id, file) in TEXTURES {
            let available = texture_available(id, vrc_plus);
            let current = kind == "texture" && texture_id == id;
            let label: SharedString = if !available && texture_requires_vrc_plus(id) {
                hint.clone()
            } else {
                texture_label(id).into()
            };
            let target = self.decorations.clone();
            let editor_target = this.clone();
            tiles.push(
                SelectableTile::new(
                    SharedString::from(format!("profile-background-{id}")),
                    label,
                    TilePreview::Image(texture_image_url(file).into()),
                )
                .cover()
                .aspect(aspect)
                .current(current)
                .locked(!available, true)
                .busy(pending == id)
                .inert(busy || !available || current)
                .on_click(move |_, cx| {
                    editor_target.update(cx, |d, cx| {
                        d.show_editor = false;
                        cx.notify();
                    });
                    target.update(cx, |d, cx| {
                        d.update_background(
                            id.to_string(),
                            serde_json::json!({
                                "backgroundType": "texture",
                                "backgroundTextureId": id,
                            }),
                            cx,
                        )
                    })
                })
                .into_any_element(),
            );
        }

        let editor = self.show_editor.then(|| {
            let apply_target = self.decorations.clone();
            let colors = draft_top.zip(draft_bottom);
            let unchanged = colors
                .as_ref()
                .is_some_and(|(a, b)| *a == current_top && *b == current_bottom)
                && kind == "gradient";
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .p(px(8.))
                .rounded(radius_lg())
                .border_1()
                .border_color(p.get("border"))
                .bg(p.alpha("muted", 20.))
                .child(color_field(
                    t("dialog.inventory.gradient_top", cx),
                    &self.top,
                    busy,
                    cx,
                ))
                .child(color_field(
                    t("dialog.inventory.gradient_bottom", cx),
                    &self.bottom,
                    busy,
                    cx,
                ))
                .child(div().flex_1())
                .child(
                    Button::new(
                        "profile-background-apply-gradient",
                        t("dialog.inventory.apply_gradient", cx),
                    )
                    .variant(ButtonVariant::Default)
                    .size(ButtonSize::Sm)
                    .disabled(busy || colors.is_none() || unchanged)
                    .on_click(move |_, _, cx| {
                        if let Some((top, bottom)) = colors.clone() {
                            apply_target.update(cx, |d, cx| {
                                d.update_background(
                                    GRADIENT_PENDING_KEY.to_string(),
                                    gradient_update(&top, &bottom),
                                    cx,
                                )
                            });
                        }
                    }),
                )
        });

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(editor)
            .child(div().grid().grid_cols(columns).gap(px(8.)).children(tiles))
    }
}

/// The background picker as the tab's body.
pub(super) fn background_picker(
    session: &Entity<Session>,
    decorations: &Entity<Decorations>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<BackgroundPicker> {
    let (session, decorations) = (session.clone(), decorations.clone());
    cx.new(|cx| BackgroundPicker::new(session, decorations, window, cx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_background_change_moves_the_saved_values() {
        let user = json!({
            "bio": "a",
            "backgroundType": "gradient",
            "backgroundGradientTop": "#112233",
            "backgroundGradientBottom": "#445566",
        });
        let mut other = user.clone();
        other["bio"] = json!("b");
        assert_eq!(Saved::of(&user), Saved::of(&other));
        assert_ne!(Saved::of(&user), Saved::of(&json!({})));
    }
}
