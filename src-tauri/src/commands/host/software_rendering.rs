#![allow(non_snake_case)]

use tauri::State;

use crate::bootstrap::software_rendering;
use crate::error::AppError;
use crate::state::AppState;

/// `None` where the setting does not apply (anything but Windows).
#[tauri::command]
#[specta::specta]
pub fn app__get_software_rendering(state: State<'_, AppState>) -> Option<bool> {
    cfg!(target_os = "windows").then(|| software_rendering::enabled(&state))
}

#[tauri::command]
#[specta::specta]
pub fn app__set_software_rendering(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, AppError> {
    software_rendering::set(&state, enabled).map_err(AppError::Custom)?;
    Ok(enabled)
}
