use vrcx_0_application::auth::{
    AuthenticatedRuntimePhase, LoginSessionEnd, SavedAuthAutoLoginStatus, SavedAuthSnapshot,
    SavedCredentialSnapshot, SavedCredentialUser, SavedLoginParamsSnapshot,
};
use vrcx_0_application_core::{
    BackendRuntimeAuthStatus, BackendRuntimeGameLogStatus, BackendRuntimeMode, BackendRuntimePhase,
    BackendRuntimeProcessStatus, BackendRuntimeSnapshot, FriendProfileLoadStatusPayload,
    RuntimeRealtimeTransportEpoch, RuntimeVrchatAuthFailurePayload,
};
use vrcx_0_core::realtime::RealtimeWsStatus;
use vrcx_0_core::OwnerId;

use super::*;

fn backend(
    mode: BackendRuntimeMode,
    auth_status: BackendRuntimeAuthStatus,
) -> BackendRuntimeSnapshot {
    BackendRuntimeSnapshot {
        mode,
        phase: BackendRuntimePhase::Running,
        auth_status,
        auth_user_id: "usr_1".into(),
        auth_display_name: String::new(),
        ws_status: RealtimeWsStatus::Idle,
        game_log_status: BackendRuntimeGameLogStatus::Idle,
        process_status: BackendRuntimeProcessStatus::Unknown,
        game_log_persisted_count: 0,
        last_error: None,
        updated_at: String::new(),
        friend_profile_load: FriendProfileLoadStatusPayload::default(),
    }
}

fn signed_in() -> BackendRuntimeSnapshot {
    backend(
        BackendRuntimeMode::Foreground,
        BackendRuntimeAuthStatus::Authenticated,
    )
}

fn failure(
    owner: &str,
    status_code: i32,
    transport: Option<RuntimeRealtimeTransportEpoch>,
) -> RuntimeVrchatAuthFailurePayload {
    RuntimeVrchatAuthFailurePayload {
        owner_user_id: OwnerId::new(owner),
        endpoint: "https://api.example.test/api/1".into(),
        path: "auth/user".into(),
        reason: "Missing Credentials".into(),
        status_code,
        auth_scope_generation: 4,
        realtime_transport: transport,
    }
}

fn epoch() -> RuntimeRealtimeTransportEpoch {
    RuntimeRealtimeTransportEpoch {
        client_run_id: 2,
        generation: 3,
        session_generation: 5,
    }
}

const READY: AuthenticatedRuntimePhase = AuthenticatedRuntimePhase::Ready;

#[test]
fn a_401_for_the_signed_in_user_ends_their_session() {
    let end = expired_session_end(&failure("usr_1", 401, None), &signed_in(), READY);
    assert_eq!(
        end,
        Some(LoginSessionEnd::Invalidated {
            expected_user_id: "usr_1".into(),
            expected_auth_scope_generation: 4,
            expected_realtime_transport: None,
        })
    );
}

#[test]
fn a_403_counts_only_from_the_realtime_transport() {
    assert!(expired_session_end(&failure("usr_1", 403, None), &signed_in(), READY).is_none());
    let end = expired_session_end(&failure("usr_1", 403, Some(epoch())), &signed_in(), READY);
    assert!(matches!(
        end,
        Some(LoginSessionEnd::Invalidated {
            expected_realtime_transport: Some(_),
            ..
        })
    ));
    assert!(expired_session_end(&failure("usr_1", 500, None), &signed_in(), READY).is_none());
}

#[test]
fn ignores_other_users_and_sessions_not_in_use() {
    assert!(expired_session_end(&failure("usr_2", 401, None), &signed_in(), READY).is_none());
    let signed_out = backend(
        BackendRuntimeMode::Foreground,
        BackendRuntimeAuthStatus::SignedOut,
    );
    assert!(expired_session_end(&failure("usr_1", 401, None), &signed_out, READY).is_none());
    let background = backend(
        BackendRuntimeMode::Background,
        BackendRuntimeAuthStatus::Authenticated,
    );
    assert!(expired_session_end(&failure("usr_1", 401, None), &background, READY).is_none());
    for phase in [
        AuthenticatedRuntimePhase::Idle,
        AuthenticatedRuntimePhase::Error,
        AuthenticatedRuntimePhase::Stopped,
    ] {
        assert!(expired_session_end(&failure("usr_1", 401, None), &signed_in(), phase).is_none());
    }
    assert!(expired_session_end(
        &failure("usr_1", 401, None),
        &signed_in(),
        AuthenticatedRuntimePhase::Starting
    )
    .is_some());
}

#[test]
fn keys_match_the_former_ui_dedup() {
    let session = expired_session_end(&failure("usr_1", 401, None), &signed_in(), READY).unwrap();
    assert_eq!(session_end_key(&session), "usr_1:4:session");
    let realtime =
        expired_session_end(&failure("usr_1", 403, Some(epoch())), &signed_in(), READY).unwrap();
    assert_eq!(session_end_key(&realtime), "usr_1:4:2:3:5");
}

#[test]
fn one_claim_per_key_until_it_is_dropped() {
    let guard = SessionExpiryGuard::default();
    let first = guard.try_claim("usr_1:4:session".into());
    assert!(first.is_some());
    assert!(guard.try_claim("usr_1:4:session".into()).is_none());
    assert!(guard.try_claim("usr_1:5:session".into()).is_some());
    drop(first);
    assert!(guard.try_claim("usr_1:4:session".into()).is_some());
}

fn saved(has_login_credentials: bool) -> SavedAuthSnapshot {
    SavedAuthSnapshot {
        last_user_logged_in: Some("usr_1".into()),
        saved_credentials_list: vec![SavedCredentialSnapshot {
            user: SavedCredentialUser {
                id: "usr_1".into(),
                display_name: None,
                username: None,
                icon_url: None,
            },
            login_params: SavedLoginParamsSnapshot {
                username: "name".into(),
            },
            has_login_credentials,
            has_cookies: true,
        }],
        auto_login_delay_enabled: false,
        auto_login_delay_seconds: 0,
        auto_login_status: SavedAuthAutoLoginStatus::Available,
        auto_login_reason: String::new(),
    }
}

#[test]
fn requires_login_only_for_a_saved_account_without_a_login() {
    assert!(requires_login(Some(&saved(false)), "usr_1"));
    assert!(!requires_login(Some(&saved(true)), "usr_1"));
    assert!(!requires_login(Some(&saved(false)), "usr_2"));
    assert!(!requires_login(None, "usr_1"));
}

#[test]
fn event_shape_for_the_ui() {
    let started = serde_json::to_value(AuthSessionExpiredPayload::Started {
        user_id: "usr_1".into(),
        requires_login: true,
    })
    .unwrap();
    assert_eq!(
        started,
        serde_json::json!({"status": "started", "userId": "usr_1", "requiresLogin": true})
    );
    let unchanged = serde_json::to_value(AuthSessionExpiredPayload::Unchanged {
        user_id: "usr_1".into(),
    })
    .unwrap();
    assert_eq!(
        unchanged,
        serde_json::json!({"status": "unchanged", "userId": "usr_1"})
    );
}
