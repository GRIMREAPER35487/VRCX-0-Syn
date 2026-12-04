mod instance_lists;
mod vrchat_api;
mod vrchat_facade;
mod worlds;

#[cfg(test)]
pub(crate) use vrchat_api::TestVrchatRequestPort;
pub use vrchat_api::{
    VrchatApiFuture, VrchatApiPort, VrchatApiRuntime, VrchatRequestFuture, VrchatRequestPort,
};
pub use vrchat_facade::{AvatarListByUserQuery, VrchatRemoteFacade};
pub use vrcx_0_contracts::vrchat_requests::{
    AvatarListSort, AvatarReleaseStatus, AvatarUpdateRequest, CalendarDiscoverParams,
    CalendarListParams, EmojiLoopStyle, EmojiUploadParams, GroupCalendarEventAccessType,
    GroupCalendarEventMutation, GroupCalendarRecurrence, GroupCalendarRecurrenceEnd,
    GroupCalendarRecurrenceFrequency, GroupSearchParams, ImageAnimationStyle, ImageMaskTag,
    InstanceCreateGroupAccessType, InstanceCreateMinimumAvatarPerformance, InstanceCreateRegion,
    InstanceCreateRequest, InstanceCreateType, InventoryItemUpdateRequest, InventoryListParams,
    InventoryOrder, InviteMessageType, MediaAssetUploadRequest, MediaFileListParams, MediaFileTag,
    ModerationReportType, PrintUploadParams, ProfileDecorationEquipSlot, QueryOrder,
    ReleaseStatusFilter, RequestInviteRequest, UserSearchCustomField, UserSearchParams,
    UserSearchSort, WorldRatingValue, WorldSearchParams, WorldSearchSort, WorldUpdateRequest,
};
pub use worlds::{
    deserialize_nonnegative_i32, WorldRemoteFuture, WorldRemoteOperation, WorldRemotePort,
    WorldRemoteRuntime, WorldRemoteScope, WorldResponseProjectionPort,
};

/// Shapes successful world responses (one world or a list) for the UI.
pub fn shape_worlds(
    mut response: vrcx_0_contracts::vrchat_api::VrchatResponse,
) -> vrcx_0_contracts::vrchat_api::VrchatResponse {
    if (200..300).contains(&response.status) {
        if let Some(data) = vrcx_0_core::entity_profile::shape_world_response_body(&response.data) {
            response.data = data;
        }
    }
    response
}
