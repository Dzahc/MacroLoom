//! Display-referenced file semantics, independent of Windows enumeration and desktop injection.
use crate::macro_format::{
    self, Display, EventData, MacroDocument, RecordedEvent, ValidationError,
};

/// Persisted monitor-path identity namespace shared with the verified diagnostic.
pub const ID_PREFIX: &str = "windows-monitor-path-v1:";
/// Native rotations include both flipped orientations.
pub const ORIENTATIONS: std::ops::RangeInclusive<u32> = 1..=4;
const MAX_ID_BYTES: usize = 256;
const COORDINATE_FIELD: &str = "recording.coordinateSpace";
const IDENTITY_FIELD: &str = "recording.displays.identity";
const SPACE_MISMATCH: &str = "Coordinate space does not match schema version";
const INVALID_IDENTITY: &str = "Invalid display identity";
const DUPLICATE_IDENTITY_OR_ORIENTATION: &str = "Duplicate display identity or invalid orientation";
const UNEXPECTED_REFERENCE: &str = "Unexpected display reference";
const REFERENCE_REQUIRED: &str = "Mouse event requires a display reference";
const POSITION_REQUIRED: &str = "Mouse event requires a position";
const OUTSIDE_LOCAL: &str = "Mouse target outside its recorded display's local pixels";
const OUTSIDE_RECORDED: &str =
    "Mouse target outside recorded display surfaces. Re-record this script.";
const OVERLAPPING_DISPLAYS: &str =
    "Recorded display surfaces overlap; re-record this script to identify its targets.";
const UNKNOWN_TARGET_IDENTITY: &str = "Cannot identify the display containing this mouse target.";
/// Confirmed required-monitor absence, shared by validation, playback and behavior checks.
pub const REQUIRED_UNAVAILABLE: &str = "Required display is unavailable";
/// Confirmed identity collision; never select a substitute monitor.
pub const AMBIGUOUS_DISPLAY: &str = "Required display identity is ambiguous";
const RECONNECT_GUIDANCE: &str = "Reconnect it and retry.";

const LEGACY_FIELD_PREFIX: &str = "legacy_";
const FIRST_COLLISION_SUFFIX: usize = 2;

/// Validates the schema/coordinate pairing and local references before files can reach playback.
pub fn validate(document: &MacroDocument) -> Result<(), ValidationError> {
    let expected = if document.schema_version == macro_format::MONITOR_SCHEMA_VERSION {
        macro_format::MONITOR_COORDINATES
    } else {
        macro_format::DESKTOP_COORDINATES
    };
    if document.recording.coordinate_space != expected {
        return Err(ValidationError::new(COORDINATE_FIELD, SPACE_MISMATCH));
    }
    if document.schema_version == macro_format::MONITOR_SCHEMA_VERSION {
        validate_identities(&document.recording.displays)?;
    }
    for (index, event) in document.events.iter().enumerate() {
        validate_reference(document, event).map_err(|error| {
            ValidationError::new(
                format!(
                    "{}[{index}].{}",
                    macro_format::fields::EVENTS,
                    macro_format::fields::DISPLAY
                ),
                error,
            )
        })?;
    }
    Ok(())
}

/// Checks bounded identity metadata and duplicate references without using desktop ordering.
fn validate_identities(displays: &[Display]) -> Result<(), ValidationError> {
    let mut ids = std::collections::HashSet::new();
    for display in displays {
        if let Some(identity) = &display.identity {
            if identity.id.is_empty()
                || identity.id.len() > MAX_ID_BYTES
                || identity.id.chars().any(char::is_whitespace)
            {
                return Err(ValidationError::new(IDENTITY_FIELD, INVALID_IDENTITY));
            }
            if !ORIENTATIONS.contains(&identity.orientation) || !ids.insert(&identity.id) {
                return Err(ValidationError::new(
                    IDENTITY_FIELD,
                    DUPLICATE_IDENTITY_OR_ORIENTATION,
                ));
            }
        }
    }
    Ok(())
}

/// Checks one reference and local pixel bounds; legacy/key events cannot carry a local display reference.
fn validate_reference(document: &MacroDocument, event: &RecordedEvent) -> Result<(), String> {
    if document.schema_version == macro_format::SCHEMA_VERSION || position(&event.data).is_none() {
        return if event.display.is_none() {
            Ok(())
        } else {
            Err(UNEXPECTED_REFERENCE.into())
        };
    }
    let id = event.display.as_deref().ok_or(REFERENCE_REQUIRED)?;
    let display = unique_display(&document.recording.displays, id)?;
    let (x, y) = position(&event.data).ok_or(POSITION_REQUIRED)?;
    if !local_contains(display, x, y) {
        return Err(OUTSIDE_LOCAL.into());
    }
    Ok(())
}

/// Tests local pixels against exclusive monitor dimensions without clamping.
pub fn local_contains(display: &Display, x: i32, y: i32) -> bool {
    x >= 0 && y >= 0 && (x as u32) < display.width && (y as u32) < display.height
}

/// Identifies all legacy source displays used by positioned events, rejecting gaps and overlapping surfaces.
pub fn legacy_sources(
    document: &MacroDocument,
) -> Result<std::collections::BTreeSet<usize>, String> {
    document
        .events
        .iter()
        .filter_map(|event| position(&event.data))
        .map(|(x, y)| source_index(&document.recording.displays, x, y))
        .collect()
}

/// Identifies exactly one recorded surface; overlapping clone surfaces require a fresh recording.
fn source_index(displays: &[Display], x: i32, y: i32) -> Result<usize, String> {
    let mut found = displays
        .iter()
        .enumerate()
        .filter(|(_, display)| contains(display, x, y));
    let (index, _) = found.next().ok_or(OUTSIDE_RECORDED)?;
    if found.next().is_some() {
        return Err(OVERLAPPING_DISPLAYS.into());
    }
    Ok(index)
}

/// Rewrites one observed desktop position to local pixels and an explicit identity, preserving all other event data.
pub fn localize(event: &mut RecordedEvent, displays: &[Display]) -> Result<(), String> {
    preserve_legacy_field(&mut event.extra, macro_format::fields::DISPLAY);
    let Some((x, y)) = position(&event.data) else {
        return Ok(());
    };
    let index = source_index(displays, x, y)?;
    let display = &displays[index];
    let identity = display.identity.as_ref().ok_or(UNKNOWN_TARGET_IDENTITY)?;
    event.display = Some(identity.id.clone());
    let (x, y) = crate::windows::monitor_local_position(display, x, y)?;
    set_position(&mut event.data, x, y);
    Ok(())
}

/// Retains a newly reserved legacy extension under a collision-free legacy_<field> key; existing metadata is never overwritten.
pub fn preserve_legacy_field(extra: &mut serde_json::Map<String, serde_json::Value>, field: &str) {
    let Some(value) = extra.remove(field) else {
        return;
    };
    let base = format!("{LEGACY_FIELD_PREFIX}{field}");
    let mut key = base.clone();
    let mut suffix = FIRST_COLLISION_SUFFIX;
    // Input is bounded to 16 MiB, so the number of occupied suffixes cannot overflow usize.
    while extra.contains_key(&key) {
        key = format!("{base}_{suffix}");
        suffix += 1;
    }
    extra.insert(key, value);
}

/// Replaces a positioned payload's point while leaving its type, button/wheel data and key metadata untouched.
pub fn set_position(data: &mut EventData, next_x: i32, next_y: i32) {
    match data {
        EventData::KeyDown { .. } | EventData::KeyUp { .. } => {}
        EventData::MouseDown { x, y, .. }
        | EventData::MouseUp { x, y, .. }
        | EventData::MouseMove { x, y }
        | EventData::MouseWheel { x, y, .. } => {
            *x = next_x;
            *y = next_y;
        }
    }
}

/// Compares required pixel dimensions/scale and stored rotation; legacy files had no rotation metadata.
pub fn same_mode(recorded: &Display, actual: &Display) -> bool {
    recorded.width == actual.width
        && recorded.height == actual.height
        && recorded.scale_factor == actual.scale_factor
        && same_orientation(recorded, actual)
}

/// Compares recorded rotation when available without treating desktop placement as orientation.
fn same_orientation(recorded: &Display, actual: &Display) -> bool {
    match &recorded.identity {
        None => true,
        Some(identity) => actual
            .identity
            .as_ref()
            .is_some_and(|current| current.orientation == identity.orientation),
    }
}

/// Matches exactly one physical identity; missing and ambiguous matches never select arbitrary displays.
pub fn unique_display<'a>(displays: &'a [Display], id: &str) -> Result<&'a Display, String> {
    let mut matches = displays.iter().filter(|display| {
        display
            .identity
            .as_ref()
            .is_some_and(|identity| identity.id == id)
    });
    let display = matches
        .next()
        .ok_or_else(|| format!("{REQUIRED_UNAVAILABLE}: {id}. {RECONNECT_GUIDANCE}"))?;
    if matches.next().is_some() {
        return Err(format!("{AMBIGUOUS_DISPLAY}: {id}."));
    }
    Ok(display)
}

/// Returns a positioned event's stored coordinates; key events have no display dependency.
pub fn position(data: &EventData) -> Option<(i32, i32)> {
    match data {
        EventData::KeyDown { .. } | EventData::KeyUp { .. } => None,
        EventData::MouseDown { x, y, .. }
        | EventData::MouseUp { x, y, .. }
        | EventData::MouseMove { x, y }
        | EventData::MouseWheel { x, y, .. } => Some((*x, *y)),
    }
}

/// Tests physical monitor containment using widened arithmetic, excluding desktop gaps.
pub fn contains(display: &Display, x: i32, y: i32) -> bool {
    i64::from(x) >= i64::from(display.x)
        && i64::from(x) < i64::from(display.x) + i64::from(display.width)
        && i64::from(y) >= i64::from(display.y)
        && i64::from(y) < i64::from(display.y) + i64::from(display.height)
}
