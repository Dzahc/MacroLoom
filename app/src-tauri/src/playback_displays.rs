//! Session-owned display map: background observation, cheap dispatch-time lookup, and explicit invalidation.
use crate::{
    display_binding,
    input::EventKind,
    macro_format::{self, Display, MacroDocument, RecordedEvent},
};
use std::collections::{BTreeMap, HashMap};

pub const UNVERIFIABLE: &str = "Cannot verify required displays before mouse input. Check the display setup and retry playback.";
const SETTINGS_CHANGED: &str =
    "Required display resolution, scale or landscape/portrait orientation changed";

/// Observation failure is retried before the next mouse deadline; confirmed incompatibility stops immediately.
enum Observation {
    Ready(HashMap<String, Display>),
    Unverifiable(String),
    Incompatible(String),
}

/// One generation owns required settings and the newest observed geometry, never saved desktop destinations.
pub struct PlaybackDisplays {
    generation: u64,
    revision: u64,
    sequence: u64,
    required: BTreeMap<String, Display>,
    observation: Observation,
}
impl Default for PlaybackDisplays {
    /// Initializes an empty map for temporary/keyboard-only playback with no display prerequisite.
    fn default() -> Self {
        Self {
            generation: 0,
            revision: 0,
            sequence: 0,
            required: BTreeMap::new(),
            observation: Observation::Ready(HashMap::new()),
        }
    }
}
impl PlaybackDisplays {
    /// Captures required settings once, including every retained positioned event; legacy input uses its separate guard.
    pub fn new(generation: u64, document: &MacroDocument) -> Result<Self, String> {
        let mut map = Self {
            generation,
            ..Self::default()
        };
        if document.schema_version == macro_format::MONITOR_SCHEMA_VERSION {
            for id in document
                .events
                .iter()
                .filter_map(|event| event.display.as_ref())
            {
                let display = display_binding::unique_display(&document.recording.displays, id)?;
                map.required.insert(id.clone(), display.clone());
            }
        }
        Ok(map)
    }
    /// Returns whether hardware observation is needed; keyboard-only macros never enumerate displays.
    pub fn needed(&self) -> bool {
        !self.required.is_empty()
    }
    /// Reports requirements only for the current session; a temporary replay cannot inherit an older map's observation work.
    pub fn needed_for(&self, generation: u64) -> bool {
        self.generation == generation && self.needed()
    }
    /// Installs startup preparation only when it cannot regress a newer observation in the same generation.
    pub fn install(&mut self, prepared: Self) {
        if self.generation == prepared.generation
            && (prepared.sequence < self.sequence || prepared.revision < self.revision)
        {
            return;
        }
        *self = prepared;
    }
    /// Requests faster background retries only while a required observation is temporarily unverifiable.
    pub fn retry_pending(&self) -> bool {
        matches!(self.observation, Observation::Unverifiable(_))
    }

    /// Installs a worker observation only for its original session generation, replacing rather than retaining stale geometry.
    pub fn observe(
        &mut self,
        generation: u64,
        revision: u64,
        sequence: u64,
        observed: Result<Vec<Display>, String>,
    ) {
        if generation != self.generation || revision < self.revision || sequence < self.sequence {
            return;
        }
        self.revision = revision;
        self.sequence = sequence;
        self.observation = match observed {
            Ok(displays) => match_required(&self.required, &displays),
            Err(error) => Observation::Unverifiable(format!("{UNVERIFIABLE} {error}")),
        };
    }
    /// Refuses startup unless every required display has trustworthy settings and geometry.
    pub fn ready(&self) -> Result<(), String> {
        match &self.observation {
            Observation::Ready(_) => Ok(()),
            Observation::Unverifiable(error) | Observation::Incompatible(error) => {
                Err(error.clone())
            }
        }
    }
    /// Returns a confirmed required-display incompatibility; transient failures remain pending until positioned dispatch.
    pub fn incompatibility(&self, generation: u64, revision: u64) -> Option<String> {
        if generation != self.generation || revision != self.revision {
            return None;
        }
        match &self.observation {
            Observation::Incompatible(error) => Some(error.clone()),
            _ => None,
        }
    }
    /// Translates one local destination with the current valid map; unavailable/invalidated maps never inject stale coordinates.
    pub fn resolve(
        &self,
        generation: u64,
        revision: u64,
        event: &RecordedEvent,
        kind: &EventKind,
    ) -> Result<EventKind, String> {
        let Some(id) = event.display.as_deref() else {
            return Ok(kind.clone());
        };
        if self.generation != generation || self.revision != revision {
            return Err(UNVERIFIABLE.into());
        }
        self.ready()?;
        let Observation::Ready(targets) = &self.observation else {
            return Err(UNVERIFIABLE.into());
        };
        let display = targets.get(id).ok_or(UNVERIFIABLE)?;
        crate::windows::translate_monitor_event(kind, display)
    }
}

/// Resolves only required identities and settings; unused monitors cannot make the run incompatible.
fn match_required(required: &BTreeMap<String, Display>, actual: &[Display]) -> Observation {
    let mut map = HashMap::new();
    let mut pending = None;
    for (id, expected) in required {
        match match_display(id, expected, actual) {
            Ok(display) => {
                map.insert(id.clone(), display);
            }
            Err(Observation::Unverifiable(error)) => pending = Some(error),
            Err(incompatible) => return incompatible,
        }
    }
    pending.map_or(Observation::Ready(map), Observation::Unverifiable)
}

/// Distinguishes a confirmed absence/mode change from unreadable identity or scale metadata before dispatch.
fn match_display(id: &str, expected: &Display, actual: &[Display]) -> Result<Display, Observation> {
    if actual
        .iter()
        .filter(|display| {
            display
                .identity
                .as_ref()
                .is_some_and(|identity| identity.id == id)
        })
        .count()
        > 1
    {
        return Err(Observation::Incompatible(format!(
            "{}: {id}.",
            display_binding::AMBIGUOUS_DISPLAY
        )));
    }
    let current = display_binding::unique_display(actual, id).map_err(|error| {
        if actual.iter().any(|display| display.identity.is_none()) {
            Observation::Unverifiable(format!("{UNVERIFIABLE} {error}"))
        } else {
            Observation::Incompatible(error)
        }
    })?;
    if !current.scale_factor.is_finite() || current.scale_factor <= 0.0 {
        return Err(Observation::Unverifiable(UNVERIFIABLE.into()));
    }
    if !display_binding::same_mode(expected, current) {
        return Err(Observation::Incompatible(format!(
            "{SETTINGS_CHANGED}: {id}. Restore its recorded settings and retry."
        )));
    }
    Ok(current.clone())
}
