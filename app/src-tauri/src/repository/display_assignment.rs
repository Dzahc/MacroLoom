//! Explicit per-script conversion with an immutable original copy outside macro discovery.
use super::property_save::{unchanged_bytes, StagedFile, SAVED_REFRESH_FAILED};
use super::{digest, read_bounded, Entry, LibraryState, Repository};
use crate::{
    display_binding,
    macro_format::{self, Display, MacroDocument},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Backup subdirectory is never scanned as an active macro library.
pub const BACKUP_DIRECTORY: &str = ".originals";
const BACKUP_EXTENSION: &str = "original";
const BACKUP_FAILED: &str = "Cannot preserve original script";
const CONVERTED_TOO_LARGE: &str = "Converted script exceeds the file size limit";
const BACKUP_DIFFERENT: &str = "Retained original copy differs; conversion refused.";

pub const ASSIGNMENT_REQUIRED: &str =
    "Assign monitors for this script before playback using Assign monitors in the library.";
const NOT_LEGACY: &str = "This script does not need monitor assignment.";
const STALE_PLAN: &str =
    "The script changed after assignment opened. Close the dialog and try again.";
const INVALID_MAPPING: &str =
    "Confirm exactly one distinct current monitor for every required recorded display.";
const INCOMPATIBLE: &str = "Selected monitor must have the recorded resolution and scale.";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
/// One user-confirmed source-index to current physical-monitor mapping; paths never enter the request.
pub struct Assignment {
    pub source: usize,
    pub target: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
/// Required recorded geometry presented for an explicit per-script choice.
pub struct RecordedDisplay {
    pub index: usize,
    pub display: Display,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
/// Frozen file identity plus current monitor choices; submit revalidates both independently.
pub struct AssignmentPlan {
    pub macro_id: String,
    pub name: String,
    pub duration_ms: u64,
    pub fingerprint: String,
    pub recorded: Vec<RecordedDisplay>,
    pub available: Vec<Display>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
/// Conversion receipt keeps disk commit authoritative even if library cache publication fails.
pub struct AssignmentCommit {
    pub backup: PathBuf,
    pub library: Option<LibraryState>,
    pub warning: String,
}

/// Returns whether mouse events in an absolute-coordinate script require the owner's assignment.
pub fn required(document: &MacroDocument) -> bool {
    document.schema_version == macro_format::SCHEMA_VERSION
        && document
            .events
            .iter()
            .any(|event| display_binding::position(&event.data).is_some())
}

impl Repository {
    /// Loads a fingerprint-checked legacy script and exposes only required source displays and unambiguous choices.
    pub fn monitor_assignment(
        &self,
        id: &str,
        current: &[Display],
    ) -> Result<AssignmentPlan, String> {
        let document = self.read(id)?;
        if !required(&document) {
            return Err(NOT_LEGACY.into());
        }
        let (_, fingerprint) = self.association(id)?;
        let sources = display_binding::legacy_sources(&document)?;
        Ok(AssignmentPlan {
            macro_id: id.into(),
            name: document.name.clone(),
            duration_ms: document.duration_ms,
            fingerprint: hex_digest(&fingerprint),
            recorded: sources
                .into_iter()
                .map(|index| RecordedDisplay {
                    index,
                    display: document.recording.displays[index].clone(),
                })
                .collect(),
            available: current
                .iter()
                .filter(|display| usable(display, current))
                .cloned()
                .collect(),
        })
    }

    /// Validates explicit mappings and the original fingerprint, preserves exact bytes, then atomically installs a converted file.
    pub fn reassign_displays(
        &self,
        id: &str,
        fingerprint: &str,
        assignments: &[Assignment],
        current: &[Display],
    ) -> Result<AssignmentCommit, String> {
        let (path, expected) = self.save_association(id).map_err(diagnostic)?;
        if hex_digest(&expected) != fingerprint {
            return Err(STALE_PLAN.into());
        }
        let original = unchanged_bytes(&path, &expected).map_err(diagnostic)?;
        let document = macro_format::decode(&original).map_err(diagnostic)?;
        let converted = convert(document, assignments, current)?;
        self.commit_assignment(path, converted, &expected, &original)
    }

    /// Prepares all fallible cache/serialization work before atomic commit; failed writes retain original and backup.
    fn commit_assignment(
        &self,
        path: PathBuf,
        document: MacroDocument,
        expected: &[u8],
        original: &[u8],
    ) -> Result<AssignmentCommit, String> {
        let bytes = serde_json::to_vec_pretty(&document).map_err(|error| error.to_string())?;
        if bytes.len() as u64 > macro_format::MAX_FILE_BYTES {
            return Err(CONVERTED_TOO_LARGE.into());
        }
        let validated = macro_format::decode(&bytes).map_err(diagnostic)?;
        let id = validated.id.clone();
        let entry =
            Entry::from_document(path.clone(), validated, digest(&bytes)).map_err(diagnostic)?;
        let backup = preserve_original(&self.directory, &id, expected, original)?;
        let staged = StagedFile::write(&self.directory, &bytes).map_err(diagnostic)?;
        unchanged_bytes(&path, expected).map_err(diagnostic)?;
        staged.commit(&path).map_err(diagnostic)?;
        let library = self.install_saved(&id, entry);
        let warning = if library.is_err() {
            SAVED_REFRESH_FAILED.into()
        } else {
            String::new()
        };
        Ok(AssignmentCommit {
            backup,
            library: library.ok(),
            warning,
        })
    }
}

/// Returns whether a current monitor has a nonempty, unique identity and readable settings.
fn usable(display: &Display, current: &[Display]) -> bool {
    display.identity.as_ref().is_some_and(|identity| {
        !identity.id.is_empty() && display_binding::unique_display(current, &identity.id).is_ok()
    }) && display.scale_factor.is_finite()
        && display.scale_factor > 0.0
}

/// Converts only explicitly mapped source surfaces, preserving all timing, properties and unrelated metadata.
fn convert(
    mut document: MacroDocument,
    assignments: &[Assignment],
    current: &[Display],
) -> Result<MacroDocument, String> {
    if !required(&document) {
        return Err(NOT_LEGACY.into());
    }
    let sources = display_binding::legacy_sources(&document)?;
    let mappings: BTreeMap<_, _> = assignments
        .iter()
        .map(|assignment| (assignment.source, assignment.target.as_str()))
        .collect();
    let targets: BTreeSet<_> = assignments
        .iter()
        .map(|assignment| &assignment.target)
        .collect();
    if sources != mappings.keys().copied().collect()
        || assignments.len() != mappings.len()
        || targets.len() != mappings.len()
    {
        return Err(INVALID_MAPPING.into());
    }
    for display in &mut document.recording.displays {
        display_binding::preserve_legacy_field(&mut display.extra, macro_format::fields::IDENTITY);
    }
    bind_sources(&mut document.recording.displays, mappings, current)?;
    for event in &mut document.events {
        display_binding::localize(event, &document.recording.displays)?;
    }
    document.schema_version = macro_format::MONITOR_SCHEMA_VERSION;
    document.recording.coordinate_space = macro_format::MONITOR_COORDINATES.into();
    Ok(document)
}

/// Replaces identity metadata only after matching current settings; placement is deliberately unrestricted.
fn bind_sources(
    recorded: &mut [Display],
    mappings: BTreeMap<usize, &str>,
    current: &[Display],
) -> Result<(), String> {
    for (index, id) in mappings {
        let target = display_binding::unique_display(current, id)?;
        let source = recorded.get_mut(index).ok_or(INVALID_MAPPING)?;
        if !usable(target, current) || !display_binding::same_mode(source, target) {
            return Err(INCOMPATIBLE.into());
        }
        source.identity = target.identity.clone();
    }
    Ok(())
}

/// Writes a content-addressed byte-for-byte original with create-new semantics; existing retained copies are never overwritten.
fn preserve_original(
    directory: &Path,
    id: &str,
    fingerprint: &[u8],
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let backups = directory.join(BACKUP_DIRECTORY);
    fs::create_dir_all(&backups).map_err(|error| format!("{BACKUP_FAILED}: {error}"))?;
    let path = backups.join(format!(
        "{id}-{}.{BACKUP_EXTENSION}",
        hex_digest(fingerprint)
    ));
    match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut file) => {
            if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                drop(file);
                let _ = fs::remove_file(&path);
                return Err(format!("{BACKUP_FAILED}: {error}"));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            if read_bounded(&path).map_err(diagnostic)? != bytes {
                return Err(BACKUP_DIFFERENT.into());
            }
        }
        Err(error) => return Err(format!("{BACKUP_FAILED}: {error}")),
    }
    Ok(path)
}

/// Renders a source digest as an opaque plan/backup token without exposing its file path.
fn hex_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Converts a structured file/storage diagnostic to command feedback while preserving the field name.
fn diagnostic(error: macro_format::ValidationError) -> String {
    format!("{}: {}", error.field, error.message)
}
