//! Profile decorations (`ProfileDecorations.tsx`): the avatar frame, the
//! nameplate banner behind a name, the profile effect, and the hover that
//! plays their animations (`useDecorationHover`).
//!
//! Templates come from the slot's cosmetics index, else the inventory
//! template (`getProfileDecorationTemplate`), fetched once per session; a
//! failed fetch is tried again after a while.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, relative, App, ElementId, Entity, Hsla,
    ObjectFit, SharedString, Window,
};
use serde_json::Value;
use vrcx_0_contracts::vrchat_requests::ProfileDecorationEquipSlot;
use vrcx_0_native_kit::images::AnimatedImage;
use vrcx_0_native_kit::scale::px;

use super::json::s;
use super::user::{hex, image_url};
use crate::session::Session;

/// `DECORATION_FADE_OUT_MS`: the animation fades out over this once the
/// hover ends.
const FADE_OUT: Duration = Duration::from_millis(500);

/// How long a failed template fetch is left before the next one.
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

fn retry_due(failed: Instant, now: Instant) -> bool {
    now.duration_since(failed) >= RETRY_AFTER
}

/// A decoration template: its still and animated drawings and, for
/// nameplates, the gradient behind them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decoration {
    /// `assets[type=base]`.
    pub static_url: String,
    /// `assets[type=mainAnimation]`.
    pub animated_url: String,
    /// `metadata.gradientStart` / `gradientEnd` (`#rrggbb`).
    pub gradient: Option<(Hsla, Hsla)>,
}

/// `normalizeProfileAppearanceColor`: six hex digits, with or without `#`.
fn appearance_color(value: Option<&Value>) -> Option<Hsla> {
    let text = value?.as_str()?.trim().trim_start_matches('#');
    (text.len() == 6 && text.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| hex(&format!("#{text}")))
        .flatten()
}

impl Decoration {
    /// `resolveProfileDecorationAssetUrls` and the nameplate gradient.
    pub fn from_item(item: &Value) -> Self {
        let metadata = item.get("metadata");
        let asset = |kind: &str| {
            let found = metadata
                .and_then(|m| m.get("assets"))
                .and_then(Value::as_array)
                .and_then(|assets| {
                    assets
                        .iter()
                        .find(|a| a.get("type").and_then(Value::as_str) == Some(kind))
                });
            s(found, "url").to_string()
        };
        let start = appearance_color(metadata.and_then(|m| m.get("gradientStart")));
        let end = appearance_color(metadata.and_then(|m| m.get("gradientEnd")));
        Self {
            static_url: asset("base"),
            animated_url: asset("mainAnimation"),
            gradient: start.zip(end),
        }
    }
}

#[derive(Clone)]
enum Lookup {
    Pending,
    Known(Rc<Decoration>),
    /// The fetch failed at this time.
    Missing(Instant),
}

fn slot_key(slot: ProfileDecorationEquipSlot) -> u8 {
    match slot {
        ProfileDecorationEquipSlot::IconFrame => 0,
        ProfileDecorationEquipSlot::ProfileEffect => 1,
        ProfileDecorationEquipSlot::NameplateEffect => 2,
    }
}

/// Decoration templates by slot and id. Cheap to clone (shared).
#[derive(Clone, Default)]
pub struct Decorations(Rc<RefCell<HashMap<(u8, String), Lookup>>>);

impl Decorations {
    /// The template once fetched; the first call starts the fetch.
    pub fn get(
        &self,
        slot: ProfileDecorationEquipSlot,
        template_id: &str,
        session: &Entity<Session>,
        cx: &mut App,
    ) -> Option<Rc<Decoration>> {
        let id = template_id.trim();
        if id.is_empty() {
            return None;
        }
        let key = (slot_key(slot), id.to_string());
        match self.0.borrow().get(&key) {
            Some(Lookup::Known(item)) => return Some(item.clone()),
            Some(Lookup::Missing(failed)) if retry_due(*failed, Instant::now()) => {}
            Some(_) => return None,
            None => {}
        }
        // Without a backend the key stays absent and is asked again.
        let backend = session.read(cx).backend.clone()?;
        self.0.borrow_mut().insert(key.clone(), Lookup::Pending);
        let (cache, weak, lookup) = (self.0.clone(), session.downgrade(), id.to_string());
        cx.spawn(async move |cx| {
            let item = backend
                .call_async(move |h| async move {
                    let remote = h.vrchat_remote();
                    // An error reply is often JSON too, so the status decides.
                    let parse = |status: i32, data: &str| {
                        (200..300)
                            .contains(&status)
                            .then(|| serde_json::from_str::<Value>(data).ok())
                            .flatten()
                    };
                    let index = remote
                        .cosmetics_index(slot)
                        .await
                        .ok()
                        .and_then(|r| parse(r.status, &r.data));
                    let found = index
                        .as_ref()
                        .and_then(Value::as_array)
                        .and_then(|list| {
                            list.iter().find(|item| {
                                item.get("id").and_then(Value::as_str) == Some(lookup.as_str())
                            })
                        })
                        .cloned();
                    match found {
                        Some(item) => Some(item),
                        None => remote
                            .inventory_template(lookup)
                            .await
                            .ok()
                            .and_then(|r| parse(r.status, &r.data)),
                    }
                })
                .await
                .flatten();
            cache.borrow_mut().insert(
                key,
                match item {
                    Some(item) => Lookup::Known(Rc::new(Decoration::from_item(&item))),
                    None => Lookup::Missing(Instant::now()),
                },
            );
            let _ = weak.update(cx, |_, cx| cx.notify());
        })
        .detach();
        None
    }
}

/// `DecorationImage`'s playing state: the animation shows while `active`
/// and fades out over [`FADE_OUT`] after, unless motion is reduced.
struct Playback {
    was_playing: bool,
    fading_since: Option<Instant>,
}

/// `DecorationImage`: the still drawing (resized to `resolution`), with
/// the animation over it while playing. Fills its parent.
#[allow(clippy::too_many_arguments)]
fn decoration_image(
    id: ElementId,
    item: &Decoration,
    active: bool,
    cover: bool,
    resolution: u32,
    reduce_motion: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<gpui::AnyElement> {
    let raw = if item.static_url.is_empty() {
        &item.animated_url
    } else {
        &item.static_url
    };
    if raw.is_empty() {
        return None;
    }
    let playing = active && !reduce_motion;
    let state = window.use_keyed_state((id.clone(), "playback"), cx, |_, _| {
        RefCell::new(Playback {
            was_playing: playing,
            fading_since: None,
        })
    });
    let opacity = {
        let state = state.read(cx);
        let mut s = state.borrow_mut();
        if s.was_playing != playing {
            s.was_playing = playing;
            s.fading_since = (!playing && !reduce_motion).then(Instant::now);
        }
        match s.fading_since {
            _ if playing => Some(1.),
            Some(since) => {
                let t = since.elapsed().as_secs_f32() / FADE_OUT.as_secs_f32();
                if t >= 1. {
                    s.fading_since = None;
                    None
                } else {
                    window.request_animation_frame();
                    // ease-out
                    Some(1. - (1. - (1. - t) * (1. - t)))
                }
            }
            None => None,
        }
    };
    let still = if item.static_url.is_empty() {
        item.animated_url.clone()
    } else {
        image_url(&item.static_url, resolution, "")
    };
    // `resolution` is the device-pixel width the web requests (about 2x
    // the drawn size): decode every frame no larger.
    let hint = resolution as f32 / 2.;
    let animated = &item.animated_url;
    let show_animation = opacity.is_some() && !animated.is_empty() && animated != raw;
    Some(
        div()
            .relative()
            .size_full()
            .child(
                AnimatedImage::new((id.clone(), "still"), still)
                    .size_hint(hint)
                    .fit(object_fit(cover)),
            )
            .when(show_animation, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .opacity(opacity.unwrap_or(0.))
                        .child(
                            AnimatedImage::new(
                                (id, "animation"),
                                SharedString::from(animated.clone()),
                            )
                            .size_hint(hint)
                            .fit(object_fit(cover)),
                        ),
                )
            })
            .into_any_element(),
    )
}

fn reduce_motion(session: &Entity<Session>, cx: &App) -> bool {
    session.read(cx).pref_bool("reducedMotionAndBlur", false)
}

/// `ProfileAvatarFrame`: the frame drawn `-inset-[18.75%]` around an
/// avatar of `avatar_size`, over it and under the status dot. Nothing
/// until the template arrives.
pub fn profile_avatar_frame(
    id: impl Into<ElementId>,
    template_id: &str,
    active: bool,
    avatar_size: f32,
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) -> Option<gpui::AnyElement> {
    let decorations = session.read(cx).decorations.clone();
    let item = decorations.get(
        ProfileDecorationEquipSlot::IconFrame,
        template_id,
        session,
        cx,
    )?;
    let reduce = reduce_motion(session, cx);
    let image = decoration_image(id.into(), &item, active, false, 256, reduce, window, cx)?;
    let inset = avatar_size * 0.1875;
    Some(
        div()
            .absolute()
            .left(px(-inset))
            .top(px(-inset))
            .size(px(avatar_size + inset * 2.))
            .child(image)
            .into_any_element(),
    )
}

/// `ProfileEffect`: the effect over the top of a card (`aspect-[4/5]`,
/// `inset-x-0 top-0`), `width` wide.
pub fn profile_effect(
    id: impl Into<ElementId>,
    template_id: &str,
    active: bool,
    width: f32,
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) -> Option<gpui::AnyElement> {
    let decorations = session.read(cx).decorations.clone();
    let item = decorations.get(
        ProfileDecorationEquipSlot::ProfileEffect,
        template_id,
        session,
        cx,
    )?;
    let reduce = reduce_motion(session, cx);
    let image = decoration_image(id.into(), &item, active, true, 512, reduce, window, cx)?;
    Some(
        div()
            .absolute()
            .left_0()
            .top_0()
            .w(px(width))
            .h(px(width * 5. / 4.))
            .child(image)
            .into_any_element(),
    )
}

/// The nameplate's mask (`linear-gradient(to left, black, 0.7 25%, 0.3
/// 55%, 0.08 80%, transparent)`) as alpha from the right edge.
const MASK: [(f32, f32); 5] = [(0., 1.), (0.25, 0.7), (0.55, 0.3), (0.8, 0.08), (1., 0.)];

/// `ProfileNameplate`: the banner in the right two thirds of a row
/// (`inset-y-0.5`, the row's corners), half strength until `active`, behind
/// the row's content. GPUI has no image masks, so the fade to the left is
/// drawn over it in `backdrop`, the colour behind the row; put it first in
/// a `relative` row and pass the row's `radius`.
#[allow(clippy::too_many_arguments)]
pub fn profile_nameplate(
    id: impl Into<ElementId>,
    template_id: &str,
    active: bool,
    backdrop: Hsla,
    radius: f32,
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) -> Option<gpui::AnyElement> {
    let decorations = session.read(cx).decorations.clone();
    let item = decorations.get(
        ProfileDecorationEquipSlot::NameplateEffect,
        template_id,
        session,
        cx,
    )?;
    let reduce = reduce_motion(session, cx);
    let id = id.into();
    let image = decoration_image(id, &item, active, true, 256, reduce, window, cx);
    // The mask, as strips from the left edge (100% from the right) in.
    let mut strips = Vec::new();
    for pair in MASK.windows(2).rev() {
        let (near, far) = (pair[0], pair[1]);
        // Left to right: `far` (further from the right edge) first.
        let width = far.0 - near.0;
        let from = backdrop.opacity(1. - far.1);
        let to = backdrop.opacity(1. - near.1);
        strips.push(div().h_full().w(relative(width)).bg(linear_gradient(
            90.,
            linear_color_stop(from, 0.),
            linear_color_stop(to, 1.),
        )));
    }
    Some(
        div()
            .absolute()
            .top(px(2.))
            .bottom(px(2.))
            .right_0()
            .w(relative(2. / 3.))
            .overflow_hidden()
            .rounded(px(radius))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(if active { 1. } else { 0.5 })
                    .when_some(item.gradient, |el, (start, end)| {
                        el.bg(linear_gradient(
                            90.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ))
                    })
                    .children(image),
            )
            .child(div().absolute().inset_0().flex().children(strips))
            .into_any_element(),
    )
}

/// `object-contain` or `object-cover` (`ObjectFit` is not `Clone`).
fn object_fit(cover: bool) -> ObjectFit {
    if cover {
        ObjectFit::Cover
    } else {
        ObjectFit::Contain
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_failed_fetch_is_retried_later() {
        let failed = Instant::now();
        assert!(!retry_due(failed, failed));
        assert!(!retry_due(failed, failed + RETRY_AFTER / 2));
        assert!(retry_due(failed, failed + RETRY_AFTER));
    }

    #[test]
    fn decoration_reads_assets_and_gradient() {
        let item = json!({
            "id": "tmpl",
            "metadata": {
                "assets": [
                    { "type": "base", "url": " https://x/base.png " },
                    { "type": "mainAnimation", "url": "https://x/anim.webp" }
                ],
                "gradientStart": "#ff0000",
                "gradientEnd": "00ff00"
            }
        });
        let d = Decoration::from_item(&item);
        assert_eq!(d.static_url, "https://x/base.png");
        assert_eq!(d.animated_url, "https://x/anim.webp");
        assert!(d.gradient.is_some());
        let bad = Decoration::from_item(&json!({ "metadata": { "gradientStart": "#fff" } }));
        assert_eq!(bad, Decoration::default());
    }
}
