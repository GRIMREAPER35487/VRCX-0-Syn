//! `groupConfigLimits` (`groupDialogUtils.ts`): how many links, languages
//! and roles a group may have, from the VRChat config's `constants.GROUPS`.
//! Also the dialogs' text length limits (the web inputs' `maxLength`).

use std::sync::Arc;

use gpui::{Context, Entity, Subscription, Window};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use serde_json::Value;
use vrcx_0_runtime_host_desktop::DesktopRuntimeHostState;

/// `GroupConfigLimits`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Limits {
    pub links: usize,
    pub languages: usize,
    pub roles: usize,
}

/// `groupConfigLimits` over the whole config (`None` before it has loaded):
/// a positive whole number, else 3 links, 3 languages and 50 roles.
pub(super) fn group_config_limits(config: Option<&Value>) -> Limits {
    let groups = config
        .and_then(|c| c.get("constants"))
        .and_then(|c| c.get("GROUPS"));
    let limit = |key: &str, fallback: usize| {
        groups
            .and_then(|g| g.get(key))
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .map(|n| n as usize)
            .unwrap_or(fallback)
    };
    Limits {
        links: limit("MAX_LINKS", 3),
        languages: limit("MAX_LANGUAGES", 3),
        roles: limit("MAX_ROLES", 50),
    }
}

/// `value` cut to `max` characters, with the new cursor byte offset, or
/// `None` when it fits. The excess goes from just before the cursor (what
/// was just typed or pasted), then from the end.
fn clip_typed(value: &str, cursor: usize, max: usize) -> Option<(String, usize)> {
    let over = value.chars().count().checked_sub(max).filter(|n| *n > 0)?;
    let (head, tail) = value.split_at_checked(cursor).unwrap_or((value, ""));
    let keep = head.chars().count().saturating_sub(over);
    let mut out: String = head.chars().take(keep).collect();
    let cursor = out.len();
    out.push_str(tail);
    Some((out.chars().take(max).collect(), cursor))
}

/// `maxLength` for a field: typing or pasting past `max` is taken back.
macro_rules! max_length {
    ($name:ident, $state:ty) => {
        pub(super) fn $name<V: 'static>(
            state: &Entity<$state>,
            max: usize,
            window: &mut Window,
            cx: &mut Context<V>,
        ) -> Subscription {
            cx.subscribe_in(
                state,
                window,
                move |_, state, ev: &InputEvent, window, cx| {
                    if !matches!(ev, InputEvent::Change) {
                        return;
                    }
                    let clipped = {
                        let field = state.read(cx);
                        clip_typed(field.value().as_ref(), field.cursor(), max)
                    };
                    if let Some((value, cursor)) = clipped {
                        state.update(cx, |field, cx| {
                            field.set_value(value, window, cx);
                            field.set_selected_range(cursor..cursor, cx);
                        });
                        cx.notify();
                    }
                },
            )
        }
    };
}

max_length!(input_max_length, InputState);
max_length!(textarea_max_length, TextareaState);

/// The VRChat config (`useVrchatConfigStore`'s snapshot).
pub(super) async fn fetch_config(h: Arc<DesktopRuntimeHostState>) -> Option<Value> {
    let response = h.vrchat_config().get().await.ok()?;
    serde_json::from_str(&response.data).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn typing_past_the_limit_is_taken_back_where_it_was_typed() {
        assert_eq!(clip_typed("abcd", 4, 4), None);
        // Typed `X` in the middle of a full field.
        assert_eq!(clip_typed("abXcd", 3, 4), Some(("abcd".into(), 2)));
        // Pasted past the end.
        assert_eq!(clip_typed("abcdef", 6, 4), Some(("abcd".into(), 4)));
        assert_eq!(
            clip_typed("\u{e9}\u{e9}\u{e9}", 6, 2),
            Some(("\u{e9}\u{e9}".into(), 4))
        );
        // Already too long after the cursor: cut from the end.
        assert_eq!(clip_typed("abcdef", 0, 4), Some(("abcd".into(), 0)));
    }

    #[test]
    fn limits_come_from_the_config_with_fallbacks() {
        let fallback = Limits {
            links: 3,
            languages: 3,
            roles: 50,
        };
        assert_eq!(group_config_limits(None), fallback);
        assert_eq!(
            group_config_limits(Some(&json!({"constants": {"GROUPS": {
                "MAX_LINKS": 0, "MAX_LANGUAGES": 2.5, "MAX_ROLES": "60"
            }}}))),
            fallback
        );
        assert_eq!(
            group_config_limits(Some(&json!({"constants": {"GROUPS": {
                "MAX_LINKS": 5, "MAX_LANGUAGES": 10, "MAX_ROLES": 80
            }}}))),
            Limits {
                links: 5,
                languages: 10,
                roles: 80
            }
        );
    }
}
