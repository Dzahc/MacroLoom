//! Persistent order behavior through repository operations and fresh startup snapshots.
use super::{
    loaded_repository, LibraryFolder, DOCUMENT, FILE, ID, NEWER_DATE, NEWER_ID, NEWEST_FILE,
};
use macroloom_lib::repository::manual_order::{
    ORDER_DAMAGED, ORDER_FILE, ORDER_VERSION, ORDER_WARNING,
};
use macroloom_lib::repository::Repository;
use std::fs;
const MISSING_ID: &str = "98833c94-3d18-4fb2-8a59-0cc72382b616";
const DAMAGED: &str = "{broken library order";
const NO_FILES: usize = 0;
const FIRST: usize = 0;
const BACKUP_EXTENSION: &str = "bak";
#[cfg(windows)]
const SHARE_READ: u32 = 1;

/// Creates two valid entries with distinct creation dates for explicit expected ordering.
fn pair() -> LibraryFolder {
    let folder = LibraryFolder::new();
    folder.write(FILE, DOCUMENT.as_str());
    folder.write(
        NEWEST_FILE,
        &DOCUMENT
            .replace(ID, NEWER_ID)
            .replace(super::CREATED_DATE, NEWER_DATE),
    );
    folder
}

/// Writes independently versioned ordering fixture data, including deliberately stale/duplicate identities.
fn order(folder: &LibraryFolder, ids: &[&str]) {
    folder.write(
        ORDER_FILE,
        &format!(
            r#"{{"schemaVersion":{ORDER_VERSION},"ids":{}}}"#,
            serde_json::to_string(ids).unwrap()
        ),
    );
}

/// Returns stable identities from the public metadata snapshot.
fn ids(repository: &Repository) -> Vec<String> {
    repository
        .snapshot()
        .unwrap()
        .macros
        .into_iter()
        .map(|item| item.id)
        .collect()
}

#[test]
/// Manual order survives metadata refresh, rename, and a fresh repository instance.
fn manual_order_survives_rename_refresh_and_restart() {
    let folder = LibraryFolder::new();
    folder.write(FILE, DOCUMENT.as_str());
    folder.write(
        NEWEST_FILE,
        &DOCUMENT
            .replace(ID, NEWER_ID)
            .replace(super::CREATED_DATE, NEWER_DATE),
    );
    let repository = loaded_repository(&folder);
    assert_eq!(ids(&repository), [NEWER_ID, ID]);
    repository
        .reorder(&[ID.into(), NEWER_ID.into()], |_| {})
        .unwrap();
    repository.rename(ID, super::RENAMED_MACRO_NAME).unwrap();
    repository.refresh_after_save(NEWER_ID).unwrap();
    assert_eq!(ids(&repository), [ID, NEWER_ID]);
    assert_eq!(ids(&loaded_repository(&folder)), [ID, NEWER_ID]);
}

#[test]
/// Stale/duplicate IDs are removed and externally discovered macros append oldest-first independently of saved survivors.
fn restart_reconciles_external_discovery_and_stale_ids() {
    let folder = pair();
    order(&folder, &[MISSING_ID, NEWER_ID, NEWER_ID]);
    let repository = loaded_repository(&folder);
    assert_eq!(ids(&repository), [NEWER_ID, ID]);
    repository
        .reorder(&[ID.into(), NEWER_ID.into()], |_| {})
        .unwrap();
    fs::remove_file(folder.0.join(FILE)).unwrap();
    folder.write(super::TIED_FILE, &DOCUMENT.replace(ID, super::SECOND_ID));
    folder.write(
        FILE,
        &DOCUMENT
            .replace(ID, MISSING_ID)
            .replace(super::CREATED_DATE, NEWER_DATE),
    );
    let restarted = loaded_repository(&folder);
    assert_eq!(ids(&restarted), [NEWER_ID, super::SECOND_ID, MISSING_ID]);
    assert_eq!(ids(&loaded_repository(&folder)), ids(&restarted));
}

#[test]
/// Damaged metadata falls back without touching its bytes; an explicit reorder preserves an exact recovery copy before repair.
fn damaged_order_is_toast_only_and_preserved_before_repair() {
    let folder = pair();
    folder.write(ORDER_FILE, DAMAGED);
    let repository = loaded_repository(&folder);
    let state = repository.snapshot().unwrap();
    assert_eq!(state.order_warnings, [ORDER_DAMAGED]);
    assert!(state.failures.is_empty());
    assert_eq!(
        fs::read_to_string(folder.0.join(ORDER_FILE)).unwrap(),
        DAMAGED
    );
    repository
        .reorder(&[ID.into(), NEWER_ID.into()], |_| {})
        .unwrap();
    let backups: Vec<_> = fs::read_dir(&folder.0)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            if path
                .extension()
                .is_some_and(|extension| extension == BACKUP_EXTENSION)
            {
                Some(path)
            } else {
                None
            }
        })
        .collect();
    assert_ne!(backups.len(), NO_FILES);
    assert_eq!(fs::read_to_string(&backups[FIRST]).unwrap(), DAMAGED);
    assert_eq!(ids(&loaded_repository(&folder)), [ID, NEWER_ID]);
}

#[test]
/// An unusable order path rejects reorder but does not undo a successful macro deletion or block playback reads.
fn order_failure_keeps_macro_operations_successful() {
    let folder = pair();
    let repository = loaded_repository(&folder);
    fs::remove_file(folder.0.join(ORDER_FILE)).unwrap();
    fs::create_dir(folder.0.join(ORDER_FILE)).unwrap();
    assert!(repository
        .reorder(&[ID.into(), NEWER_ID.into()], |_| {})
        .is_err());
    assert_eq!(ids(&repository), [NEWER_ID, ID]);
    let deleted = repository.delete(NEWER_ID, |_| {}).unwrap();
    assert_eq!(ids(&repository), [ID]);
    assert_eq!(deleted.order_warnings, [ORDER_WARNING]);
    assert!(!folder.0.join(NEWEST_FILE).exists());
    assert_eq!(repository.read(ID).unwrap().id, ID);
}

#[test]
/// External metadata changes are overwritten; complete no-op and malformed requests never touch disk.
fn external_changes_are_overwritten_and_noops_do_not_write() {
    let folder = pair();
    let repository = loaded_repository(&folder);
    let previous = fs::read(folder.0.join(ORDER_FILE)).unwrap();
    let revision = repository.snapshot().unwrap().revision;
    repository
        .reorder(&[NEWER_ID.into(), ID.into()], |_| {})
        .unwrap();
    assert_eq!(repository.snapshot().unwrap().revision, revision);
    assert!(repository.reorder(&[ID.into(), ID.into()], |_| {}).is_err());
    assert!(repository.reorder(&[ID.into()], |_| {}).is_err());
    assert!(repository
        .reorder(&[MISSING_ID.into(), ID.into()], |_| {})
        .is_err());
    assert_eq!(fs::read(folder.0.join(ORDER_FILE)).unwrap(), previous);
    order(&folder, &[ID]);
    repository
        .reorder(&[ID.into(), NEWER_ID.into()], |_| {})
        .unwrap();
    assert_eq!(ids(&loaded_repository(&folder)), [ID, NEWER_ID]);
}

#[test]
/// Pending order persistence excludes competing reorders, recording preflight, metadata writes, and deletion.
fn pending_reorder_enforces_repository_guards() {
    let folder = pair();
    let repository = loaded_repository(&folder);
    repository
        .reorder(&[ID.into(), NEWER_ID.into()], |state| {
            if state.reordering {
                assert!(repository
                    .reorder(&[ID.into(), NEWER_ID.into()], |_| {})
                    .is_err());
                assert!(repository.recording_preflight().is_err());
                assert!(repository.rename(ID, super::RENAMED_MACRO_NAME).is_err());
                assert!(repository.delete(ID, |_| {}).is_err());
            }
        })
        .unwrap();
    assert!(!repository.snapshot().unwrap().reordering);
}

#[cfg(windows)]
#[test]
/// An actual Windows sharing failure at replacement keeps the prior valid metadata and permits a later retry.
fn locked_order_retains_previous_valid_bytes() {
    use std::os::windows::fs::OpenOptionsExt;
    let folder = pair();
    let repository = loaded_repository(&folder);
    let previous = fs::read(folder.0.join(ORDER_FILE)).unwrap();
    let locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .open(folder.0.join(ORDER_FILE))
        .unwrap();
    assert!(repository
        .reorder(&[ID.into(), NEWER_ID.into()], |_| {})
        .is_err());
    assert_eq!(fs::read(folder.0.join(ORDER_FILE)).unwrap(), previous);
    assert_eq!(ids(&repository), [NEWER_ID, ID]);
    drop(locked);
    repository
        .reorder(&[ID.into(), NEWER_ID.into()], |_| {})
        .unwrap();
    assert_eq!(ids(&loaded_repository(&folder)), [ID, NEWER_ID]);
}
