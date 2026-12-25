//! What the editor tabs send: `userProfileRepository.updateCurrentUserProfile`
//! (media and background changes) and `getUserAppearanceProfile`
//! (`applyCurrentUserSnapshot` with `mergeCurrentUserMediaFields`), the
//! account-wide current user in the session being the dialog's profile.
//!
//! Nothing here runs until a tile, Apply or Save is clicked, except the one
//! read of your own appearance profile when the editor opens.

use gpui::{App, Entity};
use serde_json::{json, Value};
use vrcx_0_application::social::VrchatCurrentUserProfileUpdateInput;
use vrcx_0_native_kit::i18n::t;
use vrcx_0_native_kit::panels::ToastKind;

use super::super::parts;
use crate::entity::actions::{error_text, toast};
use crate::entity::json::response_json;
use crate::session::Session;

/// What `profile/{id}` owns and the editor shows: the bio, the links and the
/// pronouns, which the signed-in user's own record can lack, and the media
/// and background fields (`mergeCurrentUserMediaFields` and the
/// profile-endpoint appearance fields).
const APPEARANCE_FIELDS: [&str; 20] = [
    "bio",
    "bioLinks",
    "pronouns",
    "userIcon",
    "bannerCustomUrl",
    "iconUrl",
    "bannerUrl",
    "bannerType",
    "bannerColor",
    "iconType",
    "backgroundType",
    "backgroundTextureId",
    "backgroundGradientTop",
    "backgroundGradientBottom",
    "backgroundTemplateId",
    "iconFrame",
    "nameplateEffect",
    "profileEffect",
    "hasVrcPlus",
    "themeId",
];

/// Copies the appearance fields an appearance profile has onto the current
/// user. `userIcon` and `bannerCustomUrl` always replace (empty when
/// missing, `mergeCurrentUserMediaFields`), and so do the three decoration
/// slots, which are missing once nothing is equipped.
pub(super) fn merge_appearance(user: &mut Value, appearance: &Value) {
    let Some(user) = user.as_object_mut() else {
        return;
    };
    for key in APPEARANCE_FIELDS {
        match appearance.get(key).filter(|v| !v.is_null()) {
            Some(value) => {
                user.insert(key.into(), value.clone());
            }
            None if matches!(
                key,
                "userIcon" | "bannerCustomUrl" | "iconFrame" | "nameplateEffect" | "profileEffect"
            ) =>
            {
                user.insert(key.into(), json!(""));
            }
            None => {}
        }
    }
}

/// `getUserAppearanceProfile({ userId, asSelf: true })`, merged into the
/// session's current user (`applyCurrentUserSnapshot`).
pub(super) async fn fetch_appearance(
    backend: Option<crate::backend::Backend>,
    user_id: String,
) -> Result<Value, String> {
    parts::call(backend, move |h| async move {
        let response = h
            .vrchat_remote()
            .user_profile(user_id, true)
            .await
            .map_err(|e| e.to_string())?;
        response_json(&response, "")
    })
    .await
}

/// Reads the appearance profile and merges it into the session.
pub(super) fn refresh_appearance(
    session: &Entity<Session>,
    done: impl FnOnce(bool, &mut App) + 'static,
    cx: &mut App,
) {
    let (backend, user_id) = {
        let s = session.read(cx);
        (s.backend.clone(), s.user_id.to_string())
    };
    if user_id.is_empty() {
        // The caller may be in its own update, which `done` enters again.
        return cx.defer(move |cx| done(false, cx));
    }
    let session = session.clone();
    cx.spawn(async move |cx| {
        let asked_for = user_id.clone();
        let result = fetch_appearance(backend, user_id).await;
        cx.update(|cx| {
            let ok = match result {
                Ok(appearance) if appearance.is_object() => {
                    session.update(cx, |s, cx| {
                        // Another account can have signed in meanwhile.
                        if s.user_id.as_ref() == asked_for {
                            merge_appearance(&mut s.current_user, &appearance);
                            cx.notify();
                        }
                    });
                    true
                }
                _ => false,
            };
            done(ok, cx);
        });
    })
    .detach();
}

/// What a profile update says about itself.
pub(super) struct Update {
    /// `params`: the `CurrentUserProfileUpdateRequest`.
    pub params: Value,
    pub success_key: &'static str,
    pub fail_key: &'static str,
    /// Also `refreshCurrentUser` (the background changes).
    pub refresh_user: bool,
}

/// `updateCurrentUserProfile`, then the appearance profile again, the
/// success toast or the failure one; `done` runs with whether it went
/// through.
pub(super) fn update_profile(
    session: &Entity<Session>,
    update: Update,
    done: impl FnOnce(bool, &mut App) + 'static,
    cx: &mut App,
) {
    let (backend, user_id) = {
        let s = session.read(cx);
        (s.backend.clone(), s.user_id.to_string())
    };
    if user_id.is_empty() {
        // The caller may be in its own update, which `done` enters again.
        return cx.defer(move |cx| done(false, cx));
    }
    let session = session.clone();
    let Update {
        params,
        success_key,
        fail_key,
        refresh_user,
    } = update;
    cx.spawn(async move |cx| {
        let sent = params.clone();
        let result = parts::call(backend.clone(), move |h| async move {
            let input: VrchatCurrentUserProfileUpdateInput =
                serde_json::from_value(json!({ "params": sent })).map_err(|e| e.to_string())?;
            let response = h
                .current_user_mutations()
                .update_profile(input)
                .await
                .map_err(|e| e.to_string())?;
            parts::response_ok(response.status, &response.data)
        })
        .await;
        let appearance = match &result {
            Ok(()) => fetch_appearance(backend.clone(), user_id).await.ok(),
            Err(_) => None,
        };
        if result.is_ok() && refresh_user {
            if let Some(backend) = backend {
                let _ = backend
                    .call_async(|h| async move { h.refresh_current_user().await.ok() })
                    .await;
            }
        }
        cx.update(|cx| {
            let ok = result.is_ok();
            match result {
                Ok(()) => {
                    session.update(cx, |s, cx| {
                        // What was sent shows at once, then what the profile
                        // says.
                        if let (Some(user), Some(sent)) =
                            (s.current_user.as_object_mut(), params.as_object())
                        {
                            for (key, value) in sent {
                                user.insert(key.clone(), value.clone());
                            }
                        }
                        if let Some(appearance) = appearance.filter(Value::is_object) {
                            merge_appearance(&mut s.current_user, &appearance);
                        }
                        cx.notify();
                    });
                    toast(ToastKind::Success, t(success_key, cx), cx);
                }
                Err(message) => {
                    toast(ToastKind::Error, error_text(&message, fail_key, cx), cx);
                }
            }
            done(ok, cx);
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_appearance_merge_copies_what_the_profile_has() {
        let mut user = json!({
            "id": "usr_1",
            "displayName": "Me",
            "userIcon": "old",
            "bannerCustomUrl": "old",
            "bannerType": "customImage",
            "backgroundType": "default",
        });
        merge_appearance(
            &mut user,
            &json!({
                "displayName": "Other",
                "bannerType": "color",
                "bannerColor": "2cc968",
                "backgroundType": "gradient",
            }),
        );
        // Media URLs are replaced, even by nothing; unrelated fields stay.
        assert_eq!(user["userIcon"], "");
        assert_eq!(user["bannerCustomUrl"], "");
        assert_eq!(user["displayName"], "Me");
        assert_eq!(user["bannerType"], "color");
        assert_eq!(user["bannerColor"], "2cc968");
        assert_eq!(user["backgroundType"], "gradient");
    }

    #[test]
    fn the_details_come_from_the_profile() {
        // The signed-in user's own record has no bio or links.
        let mut user = json!({ "id": "usr_1", "tags": ["language_eng"] });
        merge_appearance(
            &mut user,
            &json!({ "bio": "hi", "bioLinks": ["https://a.example"], "pronouns": "they" }),
        );
        let details = super::super::model::read_details(&user);
        assert_eq!(details.bio, "hi");
        assert_eq!(details.bio_links, ["https://a.example"]);
        assert_eq!(details.pronouns, "they");
        assert_eq!(details.languages, ["eng"]);
    }

    #[test]
    fn the_appearance_merge_keeps_fields_the_profile_lacks() {
        let mut user = json!({ "bannerColor": "111111", "iconUrl": "keep" });
        merge_appearance(&mut user, &json!({ "iconUrl": null }));
        assert_eq!(user["bannerColor"], "111111");
        assert_eq!(user["iconUrl"], "keep");
    }
}
