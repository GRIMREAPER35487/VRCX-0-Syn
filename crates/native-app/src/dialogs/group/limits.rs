//! `groupConfigLimits` (`groupDialogUtils.ts`): how many links, languages
//! and roles a group may have, from the VRChat config's `constants.GROUPS`.

use std::sync::Arc;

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
