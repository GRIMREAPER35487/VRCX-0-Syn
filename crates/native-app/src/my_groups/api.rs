//! Shared request helpers of the group pages.

pub(crate) use crate::entity::json::response_json;

/// `userFacingErrorMessage(error, fallback)`.
pub(crate) fn user_error(message: &str, fallback: &str) -> String {
    vrcx_0_native_kit::layout::user_facing_error(message, fallback)
}
