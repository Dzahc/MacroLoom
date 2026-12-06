use crate::app_mode::AppMode;
use crate::macro_format::MacroDocument;
use crate::repository::{LibraryState, Repository};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

pub const LIBRARY_EVENT: &str = "library-state";

/// Managed repository initialization result; path failures stay user-visible without storage fallback.
pub struct LibraryService(pub Result<Arc<Repository>, String>);
impl LibraryService {
    /// Resolves the process executable without disk I/O; directory setup occurs on the loading worker.
    pub fn new() -> Self {
        Self(
            std::env::current_exe()
                .map_err(|error| error.to_string())
                .and_then(|executable| Repository::beside_executable(&executable))
                .map(Arc::new),
        )
    }
    /// Returns shared repository ownership, propagating the original initialization error.
    pub(crate) fn repository(&self) -> Result<Arc<Repository>, String> {
        self.0.clone()
    }
}

#[tauri::command]
/// Starts idempotent discovery away from UI/native loops; emits revisioned metadata during validation.
pub async fn load_library(
    app: AppHandle,
    service: State<'_, LibraryService>,
) -> Result<LibraryState, String> {
    let repository = service.repository()?;
    tauri::async_runtime::spawn_blocking(move || {
        repository.load(|state| {
            // Final command state also contains all diagnostics if delivery fails or no listener exists.
            if let Err(error) = app.emit(LIBRARY_EVENT, state) {
                eprintln!("Library update delivery failed: {error}");
            }
        });
        repository.snapshot()
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
/// Obtains a validated selected snapshot lazily; IDs resolve only through trusted loaded associations.
/// Configure/Play consumers use this boundary; this command never writes or injects input.
pub async fn macro_snapshot(
    macro_id: String,
    service: State<'_, LibraryService>,
) -> Result<MacroDocument, String> {
    let repository = service.repository()?;
    tauri::async_runtime::spawn_blocking(move || repository.read(&macro_id))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
/// Deletes a confirmed ID on a worker and publishes pending/final metadata without focus changes.
/// Prototype mode is excluded because its native sessions use a separate in-memory library.
/// Propagates missing-file/storage failures without removing cached entries or emitting success.
pub async fn delete_macro(
    macro_id: String,
    confirmation_owner: Option<String>,
    app: AppHandle,
    service: State<'_, LibraryService>,
) -> Result<LibraryState, String> {
    AppMode::current().require_library()?;
    let repository = service.repository()?;
    tauri::async_runtime::spawn_blocking(move || {
        let session = app.state::<Arc<crate::session::Session>>();
        session.mutate_confirmed(confirmation_owner.as_deref(), || {
            let result = repository.delete(&macro_id, |state| {
                if let Err(error) = app.emit(LIBRARY_EVENT, state) {
                    eprintln!("Library update delivery failed: {error}");
                }
            })?;
            session.forget_macro(&macro_id)?;
            Ok(result)
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
/// Saves a complete stable-ID order on a worker under native session/editor exclusion.
/// Close waits for the mutation result; a failed write cancels exit and preserves the prior order.
pub async fn reorder_macros(
    ids: Vec<String>,
    window: tauri::WebviewWindow,
    service: State<'_, LibraryService>,
) -> Result<LibraryState, String> {
    const MAIN: &str = "main";
    const WRONG_CALLER: &str = "Reordering is available only in the main library";
    if window.label() != MAIN {
        return Err(WRONG_CALLER.into());
    }
    AppMode::current().require_library()?;
    let repository = service.repository()?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let session = app.state::<Arc<crate::session::Session>>();
        session.mutate_confirmed(None, || {
            repository.reorder(&ids, |state| {
                if let Err(error) = app.emit(LIBRARY_EVENT, state) {
                    eprintln!("Library update delivery failed: {error}");
                }
            })
        })
    })
    .await
    .map_err(|error| error.to_string())?
}
