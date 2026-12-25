use vrcx_0_application_core::RuntimeOperationStatus;

use vrcx_0_application::auth::{
    AutoLoginOutcome, AutoLoginStartInput, LoginSessionCancelInput, LoginSessionEnd,
    LoginSessionRespondInput, LoginSessionStartInput, LoginSessionState, SavedAuthSnapshot,
};
use vrcx_0_composition::Result;

use super::DesktopRuntimeHostState;

impl DesktopRuntimeHostState {
    pub fn require_active_scope(
        &self,
        requirement: &str,
    ) -> Result<vrcx_0_application_core::RuntimeAuthScopeSnapshot> {
        let scope = self.auth_scope_snapshot();
        if scope.active && !scope.current_user_id.trim().is_empty() {
            Ok(scope)
        } else {
            Err(vrcx_0_application_core::Error::Custom(format!(
                "{requirement} requires an authenticated session."
            ))
            .into())
        }
    }

    pub fn saved_auth_snapshot(&self) -> Result<SavedAuthSnapshot> {
        Ok(vrcx_0_application::auth::saved_snapshot(
            self.runtime.desktop_assembly().auth_credentials(),
        )?)
    }

    pub fn delete_saved_credential(&self, user_id: String) -> Result<SavedAuthSnapshot> {
        Ok(vrcx_0_application::auth::delete_saved_credential(
            self.runtime.desktop_assembly().auth_credentials(),
            user_id,
        )?)
    }

    pub fn clear_saved_password(&self, user_id: String) -> Result<SavedAuthSnapshot> {
        Ok(vrcx_0_application::auth::clear_saved_password(
            self.runtime.desktop_assembly().auth_credentials(),
            user_id,
        )?)
    }

    pub async fn start_login_session(&self, input: LoginSessionStartInput) -> LoginSessionState {
        let diagnostics = self.runtime.desktop_assembly().diagnostics();
        diagnostics.record_command(
            "app__vrchat_auth_session_start",
            RuntimeOperationStatus::Running,
            "Starting a VRChat login session.",
        );
        let result = self.runtime.start_login_session(input).await;
        diagnostics.record_command(
            "app__vrchat_auth_session_start",
            RuntimeOperationStatus::Ok,
            format!("status={result:?}"),
        );
        result
    }

    pub async fn start_auto_login(&self, input: AutoLoginStartInput) -> Result<AutoLoginOutcome> {
        let diagnostics = self.runtime.desktop_assembly().diagnostics();
        diagnostics.record_command(
            "app__vrchat_auth_auto_login_start",
            RuntimeOperationStatus::Running,
            "Starting an automatic VRChat login attempt.",
        );
        let result = self.runtime.start_auto_login(input).await;
        match &result {
            Ok(outcome) => diagnostics.record_command(
                "app__vrchat_auth_auto_login_start",
                RuntimeOperationStatus::Ok,
                format!("status={outcome:?}"),
            ),
            Err(error) => diagnostics.record_command(
                "app__vrchat_auth_auto_login_start",
                RuntimeOperationStatus::Error,
                error.to_string(),
            ),
        }
        result
    }

    pub async fn respond_login_session(
        &self,
        input: LoginSessionRespondInput,
    ) -> LoginSessionState {
        self.runtime.respond_login_session(input).await
    }

    pub async fn cancel_login_session(&self, input: LoginSessionCancelInput) -> LoginSessionState {
        self.runtime.cancel_login_session(input).await
    }

    pub async fn end_login_session(
        &self,
        input: LoginSessionEnd,
    ) -> Result<Option<SavedAuthSnapshot>> {
        self.runtime.end_login_session(input).await
    }

    pub fn active_owner_id(&self) -> Option<vrcx_0_core::OwnerId> {
        let auth_scope = self.runtime.desktop_assembly().auth_scope().snapshot();
        auth_scope
            .active
            .then(|| vrcx_0_core::OwnerId::new(auth_scope.current_user_id))
    }

    pub fn auth_scope_snapshot(&self) -> vrcx_0_application_core::RuntimeAuthScopeSnapshot {
        self.runtime.desktop_assembly().auth_scope().snapshot()
    }
}

#[cfg(feature = "harness")]
impl DesktopRuntimeHostState {
    /// Signs a made-up account in without a server, with its friends (user id
    /// to `FriendBaselineEntry` map) in the realtime roster.
    pub fn harness_sign_in(
        &self,
        current_user: serde_json::Value,
        endpoint: &str,
        websocket: &str,
        friends: serde_json::Value,
    ) -> Result<()> {
        let text = |key: &str| {
            current_user
                .get(key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let user_id = text("id");
        self.runtime.desktop_assembly().auth_scope().set_identity(
            &user_id,
            text("displayName"),
            endpoint,
        );
        let friends = serde_json::from_value(friends)
            .map_err(|error| vrcx_0_application_core::Error::Custom(error.to_string()))?;
        self.runtime.realtime_runtime().start(
            user_id,
            endpoint.into(),
            websocket.into(),
            1,
            current_user,
            friends,
        )?;
        Ok(())
    }
}

impl DesktopRuntimeHostState {
    /// Ends the session the window is showing when VRChat rejects it, once
    /// per session, and tells the UI through `authSessionExpired`.
    pub async fn end_expired_session(
        &self,
        failure: &vrcx_0_application_core::RuntimeVrchatAuthFailurePayload,
    ) {
        use crate::session_expiry::{
            expired_session_end, requires_login, session_end_key, AuthSessionExpiredPayload,
        };

        let Some(end) = expired_session_end(
            failure,
            &self.backend_runtime_snapshot(),
            self.runtime.authenticated_runtime().snapshot().phase,
        ) else {
            return;
        };
        let Some(_claim) = self.session_expiry.try_claim(session_end_key(&end)) else {
            return;
        };
        let user_id = failure.owner_user_id.as_str().trim().to_string();
        let event_bus = self.runtime.desktop_assembly().event_bus().clone();
        let saved = self.saved_auth_snapshot().ok();
        event_bus.emit(AuthSessionExpiredPayload::Started {
            user_id: user_id.clone(),
            requires_login: requires_login(saved.as_ref(), &user_id),
        });
        let outcome = match self.end_login_session(end).await {
            Ok(Some(snapshot)) => AuthSessionExpiredPayload::Ended { user_id, snapshot },
            Ok(None) => AuthSessionExpiredPayload::Unchanged { user_id },
            Err(error) => {
                tracing::warn!(error = %error, "failed to end the expired VRChat session");
                AuthSessionExpiredPayload::Failed {
                    user_id,
                    message: error.to_string(),
                }
            }
        };
        event_bus.emit(outcome);
    }
}
