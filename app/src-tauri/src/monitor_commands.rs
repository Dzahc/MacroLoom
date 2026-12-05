//! Main-window monitor reassignment, serialized against capture, editors, deletion and application exit.
use crate::{
    library_commands::{LibraryService, LIBRARY_EVENT},
    repository::display_assignment::{Assignment, AssignmentCommit, AssignmentPlan},
    session::Session,
    windows,
};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

const MAIN_WINDOW: &str = "main";
const WRONG_CALLER: &str = "Monitor assignment is available only in the main library window";
const ASSIGNMENT_SAVED: &str =
    "Monitor assignments saved. Original copy retained. Start playback when ready.";
const LIBRARY_DELIVERY_FAILED: &str = "Monitor assignment library delivery failed";

/// Rejects auxiliary windows before a command can reserve a dialog or change a saved script.
fn require_main(window: &WebviewWindow) -> Result<(), String> {
    crate::app_mode::AppMode::current().require_library()?;
    if window.label() == MAIN_WINDOW {
        Ok(())
    } else {
        Err(WRONG_CALLER.into())
    }
}

#[tauri::command]
/// Claims one modal owner and loads required recorded surfaces/current monitor choices on a worker; failure releases only that owner.
pub async fn monitor_assignment(
    macro_id: String,
    owner: String,
    window: WebviewWindow,
    app: AppHandle,
) -> Result<AssignmentPlan, String> {
    require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let session = app.state::<Arc<Session>>();
        session.confirmation(&owner, true)?;
        let result = assignment_plan(&app, &macro_id);
        if result.is_err() {
            let _ = session.confirmation(&owner, false);
        }
        result
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Reads the current desktop, never a remembered display-number arrangement, and returns a fingerprint-bound plan.
fn assignment_plan(app: &AppHandle, id: &str) -> Result<AssignmentPlan, String> {
    app.state::<LibraryService>()
        .repository()?
        .monitor_assignment(id, &windows::playback_displays()?)
}

#[tauri::command]
/// Saves deliberately confirmed mappings on a worker; all native modes, file bytes and backend exclusions are rechecked.
pub async fn assign_monitors(
    macro_id: String,
    owner: String,
    fingerprint: String,
    assignments: Vec<Assignment>,
    window: WebviewWindow,
    app: AppHandle,
) -> Result<AssignmentCommit, String> {
    require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let session = app.state::<Arc<Session>>();
        // Reclaims the same owner for explicit Retry after a failed mutation released its reservation.
        session.confirmation(&owner, true)?;
        let committed = session.assign_confirmed(&owner, || {
            let current = windows::playback_displays()?;
            app.state::<LibraryService>()
                .repository()?
                .reassign_displays(&macro_id, &fingerprint, &assignments, &current)
        })?;
        if let Some(library) = &committed.library {
            if let Err(error) = app.emit(LIBRARY_EVENT, library) {
                eprintln!("{LIBRARY_DELIVERY_FAILED}: {error}");
            }
        }
        session.report(if committed.warning.is_empty() {
            ASSIGNMENT_SAVED.into()
        } else {
            committed.warning.clone()
        });
        Ok(committed)
    })
    .await
    .map_err(|error| error.to_string())?
}
