use futures_util::future::BoxFuture;

use std::sync::Arc;
use std::time::Duration;

use vrcx_0_application_core::{
    AuthenticatedMutationContext, RemoteMutationGate, Result, RuntimeAuthScope,
    RuntimeAuthScopeSnapshot,
};
use vrcx_0_contracts::vrchat_api::VrchatResponse;

use super::types::{
    VrchatCurrentUserBadgeInput, VrchatCurrentUserProfileUpdateInput, VrchatCurrentUserTagsInput,
    VrchatCurrentUserUpdateInput,
};
use vrcx_0_contracts::vrchat_requests::{
    CurrentUserProfileUpdateRequest, CurrentUserUpdateRequest,
};

/// Where the user is. A mutation reply leaves these out, and an empty default
/// would overwrite what the session knows.
const PRESENCE_FIELDS: [&str; 7] = [
    "location",
    "worldId",
    "instanceId",
    "platform",
    "travelingToInstance",
    "travelingToLocation",
    "travelingToWorld",
];

/// Shapes a successful user response; `sent` fields fill keys the response omits.
pub(crate) fn shape_user_response(
    mut response: VrchatResponse,
    sent: Option<&serde_json::Value>,
) -> VrchatResponse {
    if !(200..300).contains(&response.status) {
        return response;
    }
    let Ok(serde_json::Value::Object(mut user)) =
        serde_json::from_str::<serde_json::Value>(&response.data)
    else {
        return response;
    };
    if let Some(serde_json::Value::Object(sent)) = sent {
        for (key, value) in sent {
            user.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
    let absent = PRESENCE_FIELDS.map(|key| (key, !user.contains_key(key)));
    vrcx_0_core::user_profile::shape_user_profile(&mut user);
    for (key, absent) in absent {
        if absent {
            user.remove(key);
        }
    }
    if let Ok(data) = serde_json::to_string(&user) {
        response.data = data;
    }
    response
}

const CURRENT_USER_REMOTE_MUTATION_INTERVAL: Duration = Duration::from_millis(250);

pub type CurrentUserMutationFuture<'a> = BoxFuture<'a, Result<VrchatResponse>>;
pub type CurrentUserQueryInvalidationFuture<'a> = BoxFuture<'a, ()>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CurrentUserMutationRequest {
    Profile(CurrentUserProfileUpdateRequest),
    User(CurrentUserUpdateRequest),
    Badge {
        badge_id: String,
        hidden: bool,
        showcased: bool,
    },
    AddTags(Vec<String>),
    RemoveTags(Vec<String>),
}

pub trait CurrentUserMutationPort: Send + Sync {
    fn execute<'a>(
        &'a self,
        scope: RuntimeAuthScopeSnapshot,
        request: CurrentUserMutationRequest,
    ) -> CurrentUserMutationFuture<'a>;

    fn invalidate_user_query<'a>(
        &'a self,
        scope: RuntimeAuthScopeSnapshot,
    ) -> CurrentUserQueryInvalidationFuture<'a>;
}

#[derive(Clone)]
pub struct CurrentUserMutationRuntime {
    auth_scope: RuntimeAuthScope,
    remote_mutations: Arc<RemoteMutationGate>,
    port: Arc<dyn CurrentUserMutationPort>,
}

impl CurrentUserMutationRuntime {
    pub fn new(
        auth_scope: RuntimeAuthScope,
        remote_mutations: Arc<RemoteMutationGate>,
        port: Arc<dyn CurrentUserMutationPort>,
    ) -> Self {
        Self {
            auth_scope,
            remote_mutations,
            port,
        }
    }

    pub async fn update_profile(
        &self,
        input: VrchatCurrentUserProfileUpdateInput,
    ) -> Result<VrchatResponse> {
        self.execute(
            "Current-user profile mutation",
            CurrentUserMutationRequest::Profile(input.params),
            true,
        )
        .await
    }

    /// The returned user is shaped for the UI, with the sent fields filled in
    /// where VRChat's response leaves them out.
    pub async fn update_user(&self, input: VrchatCurrentUserUpdateInput) -> Result<VrchatResponse> {
        let sent = serde_json::to_value(&input.params).ok();
        let response = self
            .execute(
                "Current-user mutation",
                CurrentUserMutationRequest::User(input.params),
                true,
            )
            .await?;
        Ok(shape_user_response(response, sent.as_ref()))
    }

    pub async fn update_badge(&self, input: VrchatCurrentUserBadgeInput) -> Result<VrchatResponse> {
        self.execute(
            "Current-user badge mutation",
            CurrentUserMutationRequest::Badge {
                badge_id: input.badge_id,
                hidden: input.hidden,
                showcased: input.showcased,
            },
            false,
        )
        .await
    }

    pub async fn add_tags(&self, input: VrchatCurrentUserTagsInput) -> Result<VrchatResponse> {
        let response = self
            .execute(
                "Current-user tags mutation",
                CurrentUserMutationRequest::AddTags(input.tags),
                true,
            )
            .await?;
        Ok(shape_user_response(response, None))
    }

    pub async fn remove_tags(&self, input: VrchatCurrentUserTagsInput) -> Result<VrchatResponse> {
        let response = self
            .execute(
                "Current-user tags mutation",
                CurrentUserMutationRequest::RemoveTags(input.tags),
                true,
            )
            .await?;
        Ok(shape_user_response(response, None))
    }

    async fn execute(
        &self,
        label: &'static str,
        request: CurrentUserMutationRequest,
        invalidate_user_query: bool,
    ) -> Result<VrchatResponse> {
        let mutation = AuthenticatedMutationContext::capture(
            &self.auth_scope,
            self.remote_mutations.as_ref(),
            label,
        )?;
        let scope = mutation.scope().clone();
        let response = mutation
            .run_after_wait(CURRENT_USER_REMOTE_MUTATION_INTERVAL, || {
                self.port.execute(scope.clone(), request)
            })
            .await?;
        if invalidate_user_query && (200..300).contains(&response.status) {
            self.port.invalidate_user_query(scope).await;
        }
        Ok(response)
    }
}
