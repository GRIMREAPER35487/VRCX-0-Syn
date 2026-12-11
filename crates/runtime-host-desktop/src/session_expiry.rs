//! Ends the signed-in session when VRChat rejects it while the window is in
//! use. Background mode re-authenticates instead (`background_auth_recovery`).
//! The UI only shows the toast and applies the `authSessionExpired` event.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use vrcx_0_application::auth::{AuthenticatedRuntimePhase, LoginSessionEnd, SavedAuthSnapshot};
use vrcx_0_application_core::{
    BackendRuntimeAuthStatus, BackendRuntimeMode, BackendRuntimeSnapshot,
    RuntimeVrchatAuthFailurePayload,
};
use vrcx_0_contracts::RuntimeEventPayload;

use crate::auth_failure::is_actionable_runtime_auth_failure;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum AuthSessionExpiredPayload {
    /// The session is being ended. `requires_login` is true when the saved
    /// account has no stored login, so it cannot be restored silently.
    #[serde(rename_all = "camelCase")]
    Started {
        user_id: String,
        requires_login: bool,
    },
    #[serde(rename_all = "camelCase")]
    Ended {
        user_id: String,
        snapshot: SavedAuthSnapshot,
    },
    /// The session had already moved on, so nothing was ended.
    #[serde(rename_all = "camelCase")]
    Unchanged { user_id: String },
    #[serde(rename_all = "camelCase")]
    Failed { user_id: String, message: String },
}

impl RuntimeEventPayload for AuthSessionExpiredPayload {
    const EVENT_NAME: &'static str = "authSessionExpired";
}

/// The session end for an auth failure, or `None` when the failure does not
/// expire the session the window is showing.
pub fn expired_session_end(
    failure: &RuntimeVrchatAuthFailurePayload,
    backend: &BackendRuntimeSnapshot,
    runtime_phase: AuthenticatedRuntimePhase,
) -> Option<LoginSessionEnd> {
    let user_id = backend.auth_user_id.trim();
    let qualifies = is_actionable_runtime_auth_failure(failure)
        && backend.mode == BackendRuntimeMode::Foreground
        && backend.auth_status == BackendRuntimeAuthStatus::Authenticated
        && matches!(
            runtime_phase,
            AuthenticatedRuntimePhase::Starting | AuthenticatedRuntimePhase::Ready
        )
        && !user_id.is_empty()
        && failure.owner_user_id.as_str().trim() == user_id;
    qualifies.then(|| LoginSessionEnd::Invalidated {
        expected_user_id: user_id.to_string(),
        expected_auth_scope_generation: failure.auth_scope_generation,
        expected_realtime_transport: failure.realtime_transport.clone(),
    })
}

/// Repeated failures from one session share a key, so they end it once.
pub fn session_end_key(end: &LoginSessionEnd) -> String {
    match end {
        LoginSessionEnd::Logout => "logout".to_string(),
        LoginSessionEnd::Invalidated {
            expected_user_id,
            expected_auth_scope_generation,
            expected_realtime_transport,
        } => {
            let scope = format!("{expected_user_id}:{expected_auth_scope_generation}");
            match expected_realtime_transport {
                Some(t) => format!(
                    "{scope}:{}:{}:{}",
                    t.client_run_id, t.generation, t.session_generation
                ),
                None => format!("{scope}:session"),
            }
        }
    }
}

/// True when the saved account exists but has no stored login.
pub fn requires_login(saved: Option<&SavedAuthSnapshot>, user_id: &str) -> bool {
    saved
        .and_then(|saved| {
            saved
                .saved_credentials_list
                .iter()
                .find(|credential| credential.user.id == user_id)
        })
        .is_some_and(|credential| !credential.has_login_credentials)
}

#[derive(Default)]
pub struct SessionExpiryGuard {
    running: Arc<Mutex<HashSet<String>>>,
}

pub struct SessionExpiryClaim {
    running: Arc<Mutex<HashSet<String>>>,
    key: String,
}

impl SessionExpiryGuard {
    pub fn try_claim(&self, key: String) -> Option<SessionExpiryClaim> {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        running.insert(key.clone()).then(|| SessionExpiryClaim {
            running: self.running.clone(),
            key,
        })
    }
}

impl Drop for SessionExpiryClaim {
    fn drop(&mut self) {
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.key);
    }
}

#[cfg(test)]
#[path = "session_expiry/tests.rs"]
mod tests;
