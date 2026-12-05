//! File-boundary checks for monitor-local recordings and explicit legacy conversion.
use macroloom_lib::macro_format;
use macroloom_lib::repository::{display_assignment::Assignment, Repository};
use std::fs;
use std::path::PathBuf;

const LOCAL_DOCUMENT: &str = r#"{
  "schemaVersion":2,"id":"68833c94-3d18-4fb2-8a59-0cc72382b616",
  "name":"Display test","createdAt":"2026-12-04T00:00:00Z","updatedAt":"2026-12-04T00:00:00Z",
  "recording":{"platform":"windows","coordinateSpace":"monitor_local_physical_pixels",
    "keyboardLayout":"00000409","displays":[{"x":1280,"y":2160,"width":2560,"height":1440,"scaleFactor":1.0,
      "identity":{"id":"windows-monitor-path-v1:test-display","name":"Test monitor","orientation":1}}]},
  "durationMs":100,"playback":{"speed":1.0,"repeatMode":"once","totalRuns":1,"intervalMs":0},
  "events":[{"atMs":0,"type":"mouse_down","button":"left","display":"windows-monitor-path-v1:test-display","x":1393,"y":699},
    {"atMs":100,"type":"mouse_up","button":"left","display":"windows-monitor-path-v1:test-display","x":1393,"y":699}]
}"#;
const FIRST_EVENT: usize = 0;
const DISPLAY_FIELD: &str = "display";
const EVENTS_FIELD: &str = "events";
const X_FIELD: &str = "x";
const OUTSIDE_LOCAL_X: i32 = 2560;
const UNKNOWN_DISPLAY: &str = "unknown-display";
const ID: &str = "68833c94-3d18-4fb2-8a59-0cc72382b616";
const FILE_NAME: &str = "legacy.json";
const TEST_ROOT: &str = "macroloom-display-files";
const DESKTOP_X: i32 = 2673;
const DESKTOP_Y: i32 = 2859;
const LOCAL_X: i32 = 1393;
const LOCAL_Y: i32 = 699;
const BLOCKED_BACKUP: &[u8] = b"backup directory unavailable";
const IDENTITY_EXTENSION: &str = "calibrationNote";
const EXTENSION_VALUE: &str = "preserve monitor metadata";
const RENAMED_SCRIPT: &str = "Updated script";
const RETAINED_METADATA: &str = "retainedMetadata";
const SECOND_ID: &str = "windows-monitor-path-v1:second-test-display";
const SECOND_SOURCE_X: i32 = 100;
const SECOND_SOURCE_Y: i32 = 100;
const WHEEL_DELTA: i32 = 120;
const WHEEL_AT_MS: u64 = 100;
const LEGACY_IDENTITY_ANNOTATION: i32 = 42;
const EXISTING_LEGACY_FIELD: &str = "existing extension";
const LEGACY_DISPLAY_FIELD: &str = "legacy_display";
const MOVED_LEGACY_DISPLAY_FIELD: &str = "legacy_display_2";
const LEGACY_IDENTITY_FIELD: &str = "legacy_identity";
const MOVED_LEGACY_IDENTITY_FIELD: &str = "legacy_identity_2";
const UNUSED_SOURCE_ORIGIN_X: i32 = 5000;
const LEGACY_KEY_ANNOTATION: &str = r#"{"atMs":100,"type":"key_down","key":"KeyA","native":{"scanCode":30,"virtualKey":65,"extended":false},"display":"preserve monitor metadata"}"#;

/// Owns a unique test library; cleanup is confined to its named temporary root.
struct Folder(PathBuf);
impl Folder {
    /// Creates an isolated writable directory for a public repository test.
    fn new() -> Self {
        let path = std::env::temp_dir()
            .join(TEST_ROOT)
            .join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    /// Loads the real file repository, without substituting validation or cache behavior.
    fn repository(&self) -> Repository {
        let repository = Repository::new(self.0.clone());
        repository.load(|_| {});
        repository
    }
}
impl Drop for Folder {
    /// Removes only the test-owned directory after verifying its absolute parent.
    fn drop(&mut self) {
        assert!(self.0.starts_with(std::env::temp_dir().join(TEST_ROOT)));
        fs::remove_dir_all(&self.0).unwrap();
    }
}

/// Produces legacy absolute pixels from the documented two-monitor example.
fn legacy_bytes() -> Vec<u8> {
    let mut document: serde_json::Value = serde_json::from_str(LOCAL_DOCUMENT).unwrap();
    document[macro_format::fields::SCHEMA_VERSION] = macro_format::SCHEMA_VERSION.into();
    document["recording"]["coordinateSpace"] = macro_format::DESKTOP_COORDINATES.into();
    document["recording"]["displays"][FIRST_EVENT]
        .as_object_mut()
        .unwrap()
        .remove("identity");
    for event in document[EVENTS_FIELD].as_array_mut().unwrap() {
        event.as_object_mut().unwrap().remove(DISPLAY_FIELD);
        event[X_FIELD] = DESKTOP_X.into();
        event["y"] = DESKTOP_Y.into();
        event[RETAINED_METADATA] = EXTENSION_VALUE.into();
    }
    document[RETAINED_METADATA] = EXTENSION_VALUE.into();
    document["recording"][RETAINED_METADATA] = EXTENSION_VALUE.into();
    document["playback"][RETAINED_METADATA] = EXTENSION_VALUE.into();
    serde_json::to_vec_pretty(&document).unwrap()
}

#[test]
/// Reads an explicit local-coordinate file without interpreting its points as desktop coordinates.
fn monitor_local_file_round_trips_display_references() {
    let document = macro_format::decode(LOCAL_DOCUMENT.as_bytes()).expect("local file must load");
    let encoded = serde_json::to_vec(&document).expect("validated file must serialize");
    let round_trip = macro_format::decode(&encoded).expect("saved local file must reload");
    assert_eq!(
        round_trip.events[FIRST_EVENT].display,
        document.events[FIRST_EVENT].display
    );
    assert_eq!(
        round_trip.schema_version,
        macro_format::MONITOR_SCHEMA_VERSION
    );
}

#[test]
/// Rejects unknown/missing display references and out-of-range local targets before any playback.
fn invalid_local_references_and_pixels_are_rejected() {
    let original: serde_json::Value = serde_json::from_str(LOCAL_DOCUMENT).unwrap();
    let mut unknown = original.clone();
    unknown[EVENTS_FIELD][FIRST_EVENT][DISPLAY_FIELD] = UNKNOWN_DISPLAY.into();
    let mut missing = original.clone();
    missing[EVENTS_FIELD][FIRST_EVENT]
        .as_object_mut()
        .unwrap()
        .remove(DISPLAY_FIELD);
    let mut outside = original;
    outside[EVENTS_FIELD][FIRST_EVENT][X_FIELD] = OUTSIDE_LOCAL_X.into();
    for invalid in [unknown, missing, outside] {
        assert!(macro_format::decode(&serde_json::to_vec(&invalid).unwrap()).is_err());
    }
}

#[test]
/// Explicit per-script assignment preserves original bytes and reloads converted local pixels after restart.
fn confirmed_assignment_keeps_original_and_survives_restart() {
    let folder = Folder::new();
    let original = legacy_bytes();
    fs::write(folder.0.join(FILE_NAME), &original).unwrap();
    let repository = folder.repository();
    let current = macro_format::decode(LOCAL_DOCUMENT.as_bytes())
        .unwrap()
        .recording
        .displays;
    let plan = repository.monitor_assignment(ID, &current).unwrap();
    let target_id = current[FIRST_EVENT].identity.as_ref().unwrap().id.clone();
    let commit = repository
        .reassign_displays(
            ID,
            &plan.fingerprint,
            &[Assignment {
                source: FIRST_EVENT,
                target: target_id,
            }],
            &current,
        )
        .unwrap();
    assert_eq!(fs::read(&commit.backup).unwrap(), original);
    let restarted = folder.repository();
    assert_eq!(restarted.snapshot().unwrap().macros.len(), 1);
    let converted = restarted.read(ID).unwrap();
    assert_eq!(
        converted.schema_version,
        macro_format::MONITOR_SCHEMA_VERSION
    );
    assert_eq!(converted.id, ID);
    let macro_format::EventData::MouseDown { x, y, .. } = converted.events[FIRST_EVENT].data else {
        panic!("Expected converted mouse press");
    };
    assert_eq!((x, y), (LOCAL_X, LOCAL_Y));
    assert_eq!(converted.duration_ms, plan.duration_ms);
    assert_eq!(converted.extra[RETAINED_METADATA], EXTENSION_VALUE);
    assert_eq!(
        converted.recording.extra[RETAINED_METADATA],
        EXTENSION_VALUE
    );
    assert_eq!(converted.playback.extra[RETAINED_METADATA], EXTENSION_VALUE);
    assert_eq!(
        converted.events[FIRST_EVENT].extra[RETAINED_METADATA],
        EXTENSION_VALUE
    );
}

#[test]
/// Backup creation failure prevents any conversion, leaving the original script readable and byte-identical.
fn unavailable_backup_storage_preserves_original_script() {
    let folder = Folder::new();
    let original = legacy_bytes();
    fs::write(folder.0.join(FILE_NAME), &original).unwrap();
    fs::write(
        folder
            .0
            .join(macroloom_lib::repository::display_assignment::BACKUP_DIRECTORY),
        BLOCKED_BACKUP,
    )
    .unwrap();
    let repository = folder.repository();
    let current = macro_format::decode(LOCAL_DOCUMENT.as_bytes())
        .unwrap()
        .recording
        .displays;
    let plan = repository.monitor_assignment(ID, &current).unwrap();
    let assignment = Assignment {
        source: FIRST_EVENT,
        target: current[FIRST_EVENT].identity.as_ref().unwrap().id.clone(),
    };
    assert!(repository
        .reassign_displays(ID, &plan.fingerprint, &[assignment], &current)
        .is_err());
    assert_eq!(fs::read(folder.0.join(FILE_NAME)).unwrap(), original);
    assert_eq!(
        repository.read(ID).unwrap().schema_version,
        macro_format::SCHEMA_VERSION
    );
}

#[cfg(windows)]
#[test]
/// A locked destination preserves original bytes and the retained backup; Retry reuses that backup without creating duplicates.
fn failed_atomic_conversion_keeps_original_and_backup_for_retry() {
    use std::os::windows::fs::OpenOptionsExt;
    let folder = Folder::new();
    let original = legacy_bytes();
    fs::write(folder.0.join(FILE_NAME), &original).unwrap();
    let repository = folder.repository();
    let current = macro_format::decode(LOCAL_DOCUMENT.as_bytes())
        .unwrap()
        .recording
        .displays;
    let plan = repository.monitor_assignment(ID, &current).unwrap();
    let assignments = [Assignment {
        source: FIRST_EVENT,
        target: current[FIRST_EVENT].identity.as_ref().unwrap().id.clone(),
    }];
    let locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ)
        .open(folder.0.join(FILE_NAME))
        .unwrap();
    assert!(repository
        .reassign_displays(ID, &plan.fingerprint, &assignments, &current)
        .is_err());
    assert_eq!(fs::read(folder.0.join(FILE_NAME)).unwrap(), original);
    let backups = folder
        .0
        .join(macroloom_lib::repository::display_assignment::BACKUP_DIRECTORY);
    let paths: Vec<_> = fs::read_dir(&backups)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(paths.len(), 1);
    assert_eq!(fs::read(&paths[FIRST_EVENT]).unwrap(), original);
    drop(locked);
    let committed = repository
        .reassign_displays(ID, &plan.fingerprint, &assignments, &current)
        .unwrap();
    assert_eq!(committed.backup, paths[FIRST_EVENT]);
    assert_eq!(fs::read_dir(backups).unwrap().count(), 1);
    assert_eq!(fs::read(committed.backup).unwrap(), original);
}

#[test]
/// Property saves preserve unknown monitor-identity metadata just as they preserve root/event extensions.
fn monitor_identity_extensions_survive_property_saves() {
    let folder = Folder::new();
    let mut value: serde_json::Value = serde_json::from_str(LOCAL_DOCUMENT).unwrap();
    value["recording"]["displays"][FIRST_EVENT]["identity"][IDENTITY_EXTENSION] =
        EXTENSION_VALUE.into();
    fs::write(
        folder.0.join(FILE_NAME),
        serde_json::to_vec(&value).unwrap(),
    )
    .unwrap();
    let repository = folder.repository();
    let document = repository.read(ID).unwrap();
    repository
        .save_properties(ID, RENAMED_SCRIPT, &document.playback)
        .unwrap();
    let saved = serde_json::to_value(repository.read(ID).unwrap()).unwrap();
    assert_eq!(
        saved["recording"]["displays"][FIRST_EVENT]["identity"][IDENTITY_EXTENSION],
        EXTENSION_VALUE
    );
}

#[test]
/// A multi-display legacy script requires every source assignment; incomplete choices never create a backup or alter the file.
fn every_required_legacy_display_needs_an_explicit_assignment() {
    let folder = Folder::new();
    let mut legacy: serde_json::Value = serde_json::from_slice(&legacy_bytes()).unwrap();
    let mut second = legacy["recording"]["displays"][FIRST_EVENT].clone();
    second["x"] = 0.into();
    second["y"] = 0.into();
    legacy["recording"]["displays"]
        .as_array_mut()
        .unwrap()
        .push(second);
    let wheel = macro_format::RecordedEvent {
        at_ms: WHEEL_AT_MS,
        display: None,
        data: macro_format::EventData::MouseWheel {
            axis: macro_format::WheelAxis::Vertical,
            delta: WHEEL_DELTA,
            x: SECOND_SOURCE_X,
            y: SECOND_SOURCE_Y,
        },
        extra: Default::default(),
    };
    legacy[EVENTS_FIELD]
        .as_array_mut()
        .unwrap()
        .push(serde_json::to_value(wheel).unwrap());
    let original = serde_json::to_vec(&legacy).unwrap();
    fs::write(folder.0.join(FILE_NAME), &original).unwrap();
    let repository = folder.repository();
    let mut current = macro_format::decode(LOCAL_DOCUMENT.as_bytes())
        .unwrap()
        .recording
        .displays;
    let mut second_current = current[FIRST_EVENT].clone();
    second_current.x = 0;
    second_current.y = 0;
    second_current.identity.as_mut().unwrap().id = SECOND_ID.into();
    current.push(second_current);
    let plan = repository.monitor_assignment(ID, &current).unwrap();
    assert_eq!(plan.recorded.len(), current.len());
    let first = Assignment {
        source: FIRST_EVENT,
        target: current[FIRST_EVENT].identity.as_ref().unwrap().id.clone(),
    };
    assert!(repository
        .reassign_displays(
            ID,
            &plan.fingerprint,
            std::slice::from_ref(&first),
            &current
        )
        .is_err());
    assert_eq!(fs::read(folder.0.join(FILE_NAME)).unwrap(), original);
    assert!(!folder
        .0
        .join(macroloom_lib::repository::display_assignment::BACKUP_DIRECTORY)
        .exists());
    let mappings = [
        first,
        Assignment {
            source: 1,
            target: SECOND_ID.into(),
        },
    ];
    repository
        .reassign_displays(ID, &plan.fingerprint, &mappings, &current)
        .unwrap();
    let document = repository.read(ID).unwrap();
    assert_eq!(
        document.events.last().unwrap().display.as_deref(),
        Some(SECOND_ID)
    );
}

#[test]
/// Version-one extension names stay readable/editable and survive conversion even when they collide with new monitor fields.
fn legacy_reserved_name_extensions_are_preserved_through_assignment() {
    let folder = Folder::new();
    let mut legacy: serde_json::Value = serde_json::from_slice(&legacy_bytes()).unwrap();
    legacy[EVENTS_FIELD][FIRST_EVENT][DISPLAY_FIELD] = EXTENSION_VALUE.into();
    legacy[EVENTS_FIELD][FIRST_EVENT][LEGACY_DISPLAY_FIELD] = EXISTING_LEGACY_FIELD.into();
    legacy["recording"]["displays"][FIRST_EVENT]["identity"] = LEGACY_IDENTITY_ANNOTATION.into();
    legacy["recording"]["displays"][FIRST_EVENT][LEGACY_IDENTITY_FIELD] =
        EXISTING_LEGACY_FIELD.into();
    let mut unused = legacy["recording"]["displays"][FIRST_EVENT].clone();
    unused[X_FIELD] = UNUSED_SOURCE_ORIGIN_X.into();
    legacy["recording"]["displays"]
        .as_array_mut()
        .unwrap()
        .push(unused);
    legacy[EVENTS_FIELD]
        .as_array_mut()
        .unwrap()
        .push(serde_json::from_str(LEGACY_KEY_ANNOTATION).unwrap());
    fs::write(
        folder.0.join(FILE_NAME),
        serde_json::to_vec(&legacy).unwrap(),
    )
    .unwrap();
    let repository = folder.repository();
    let original = repository
        .read(ID)
        .expect("Legacy extensions must remain readable");
    let mut editable = original.playback.clone();
    editable.extra.clear();
    repository
        .save_properties(ID, RENAMED_SCRIPT, &editable)
        .unwrap();
    let edited = repository.read(ID).unwrap();
    assert_eq!(
        edited.events[FIRST_EVENT].extra[DISPLAY_FIELD],
        EXTENSION_VALUE
    );
    let current = macro_format::decode(LOCAL_DOCUMENT.as_bytes())
        .unwrap()
        .recording
        .displays;
    let plan = repository.monitor_assignment(ID, &current).unwrap();
    let assignments = [Assignment {
        source: FIRST_EVENT,
        target: current[FIRST_EVENT].identity.as_ref().unwrap().id.clone(),
    }];
    repository
        .reassign_displays(ID, &plan.fingerprint, &assignments, &current)
        .unwrap();
    let converted = repository.read(ID).unwrap();
    assert_eq!(
        converted.events[FIRST_EVENT].extra[LEGACY_DISPLAY_FIELD],
        EXISTING_LEGACY_FIELD
    );
    assert_eq!(
        converted.events[FIRST_EVENT].extra[MOVED_LEGACY_DISPLAY_FIELD],
        EXTENSION_VALUE
    );
    assert_eq!(
        converted.recording.displays[FIRST_EVENT].extra[LEGACY_IDENTITY_FIELD],
        EXISTING_LEGACY_FIELD
    );
    assert_eq!(
        converted.recording.displays[FIRST_EVENT].extra[MOVED_LEGACY_IDENTITY_FIELD],
        LEGACY_IDENTITY_ANNOTATION
    );
    assert!(converted.events.last().unwrap().display.is_none());
    assert_eq!(
        converted.events.last().unwrap().extra[LEGACY_DISPLAY_FIELD],
        EXTENSION_VALUE
    );
    assert!(converted
        .recording
        .displays
        .last()
        .unwrap()
        .identity
        .is_none());
    assert_eq!(
        converted.recording.displays.last().unwrap().extra[MOVED_LEGACY_IDENTITY_FIELD],
        LEGACY_IDENTITY_ANNOTATION
    );
}
