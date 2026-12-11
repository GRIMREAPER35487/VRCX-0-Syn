#![allow(non_snake_case)]

use tauri::State;

use crate::error::AppError;
use crate::state::AppState;
use vrcx_0_contracts::vrchat_api::{VrchatJsonResponse, VrchatResponse};
use vrcx_0_contracts::vrchat_requests::GroupSearchParams;
use vrcx_0_core::direct_access::{
    group_from_short_code, instance_from_short_name, parse_direct_access, DirectAccessResolution,
    DirectAccessTarget,
};

use super::types::{
    VrchatSearchGroupsInput, VrchatSearchShortNameInput, VrchatSearchUsersInput,
    VrchatSearchWorldsInput,
};

#[tauri::command]
#[specta::specta]
pub async fn app__vrchat_search_worlds_get(
    state: State<'_, AppState>,
    input: VrchatSearchWorldsInput,
) -> Result<VrchatResponse, AppError> {
    state
        .runtime_host()
        .vrchat_remote()
        .search_worlds(input.params, input.option)
        .await
        .map_err(AppError::from)
}

#[tauri::command]
#[specta::specta]
pub async fn app__vrchat_search_users_get(
    state: State<'_, AppState>,
    input: VrchatSearchUsersInput,
) -> Result<VrchatResponse, AppError> {
    state
        .runtime_host()
        .vrchat_remote()
        .search_users(input.params)
        .await
        .map_err(AppError::from)
}

#[tauri::command]
#[specta::specta]
pub async fn app__vrchat_search_groups_get(
    state: State<'_, AppState>,
    input: VrchatSearchGroupsInput,
) -> Result<VrchatResponse, AppError> {
    state
        .runtime_host()
        .vrchat_remote()
        .search_groups(input.params)
        .await
        .map_err(AppError::from)
}

#[tauri::command]
#[specta::specta]
pub async fn app__vrchat_search_groups_strict_get(
    state: State<'_, AppState>,
    input: VrchatSearchGroupsInput,
) -> Result<VrchatResponse, AppError> {
    state
        .runtime_host()
        .vrchat_remote()
        .search_groups_strict(input.params)
        .await
        .map_err(AppError::from)
}

#[tauri::command]
#[specta::specta]
pub async fn app__vrchat_search_instance_short_name_get(
    state: State<'_, AppState>,
    input: VrchatSearchShortNameInput,
) -> Result<VrchatResponse, AppError> {
    state
        .runtime_host()
        .vrchat_remote()
        .search_instance_short_name(input.short_name)
        .await
        .map_err(AppError::from)
}

fn search_json(response: &VrchatResponse, fallback: &str) -> Result<serde_json::Value, AppError> {
    let response = VrchatJsonResponse::from(response);
    if !(200..300).contains(&response.status) || response.has_error_field() {
        let failure = response.to_failure(fallback);
        return Err(AppError::VrchatApi {
            status_code: failure.status_code,
            message: failure.message,
        });
    }
    Ok(response.json)
}

/// Direct access ("open by ID or link"): what the pasted text opens. With
/// `lookup`, short names and group codes are resolved through the API;
/// without it nothing is fetched (paste detection).
#[tauri::command]
#[specta::specta]
pub async fn app__direct_access_resolve(
    state: State<'_, AppState>,
    input: String,
    lookup: bool,
) -> Result<DirectAccessResolution, AppError> {
    let mut resolution = parse_direct_access(&input);
    if !lookup {
        return Ok(resolution);
    }
    let remote = state.runtime_host().vrchat_remote();
    match resolution.target.clone() {
        Some(DirectAccessTarget::InstanceShortName { short_name }) => {
            let response = remote
                .search_instance_short_name(short_name.clone())
                .await
                .map_err(AppError::from)?;
            let json = search_json(&response, "Resolving the short name failed")?;
            resolution.target = instance_from_short_name(&json, &short_name);
        }
        Some(DirectAccessTarget::GroupShortCode { short_code }) => {
            let response = remote
                .search_groups_strict(GroupSearchParams {
                    query: Some(short_code.clone()),
                    ..GroupSearchParams::default()
                })
                .await
                .map_err(AppError::from)?;
            let json = search_json(&response, "Searching the group code failed")?;
            resolution.target = group_from_short_code(&json, &short_code);
        }
        _ => {}
    }
    Ok(resolution)
}
