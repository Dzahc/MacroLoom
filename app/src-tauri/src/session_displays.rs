//! Display observation runs outside session locks; dispatch only reads a generation-bound map.
use super::*;
use crate::playback_displays::{PlaybackDisplays, UNVERIFIABLE};
const DISPLAY_RETRY_INTERVAL: Duration = Duration::from_millis(10);

impl Session {
    /// Retries unverifiable observations in the background without pausing input or changing event deadlines.
    pub(crate) fn display_refresh_interval(&self) -> Duration {
        let active = self
            .lock()
            .is_ok_and(|state| matches!(state.phase, Phase::Playing | Phase::Interval));
        let pending = self
            .displays
            .lock()
            .is_ok_and(|mapping| mapping.retry_pending());
        if active && pending {
            DISPLAY_RETRY_INTERVAL
        } else {
            STATUS_INTERVAL
        }
    }
    /// Builds a fresh required map for startup; keyboard-only/temporary scripts need no display query.
    pub(super) fn prepare_playback_displays(&self, document: &MacroDocument) -> Result<(), String> {
        let generation = self.lock()?.generation;
        let mut mapping = PlaybackDisplays::new(generation, document)?;
        if mapping.needed() {
            let revision = self.platform.display_revision();
            let (sequence, observed) = self.observe_playback_displays(revision);
            mapping.observe(generation, revision, sequence, observed);
        }
        let mut current = self.displays.lock().map_err(|_| STATE_ERROR)?;
        current.install(mapping);
        current.ready()
    }
    /// Refreshes current geometry on the background status worker; late observations cannot overwrite a new generation.
    pub(super) fn refresh_playback_displays(&self) -> Result<(), String> {
        let generation = self.lock()?.generation;
        if !self
            .displays
            .lock()
            .map_err(|_| STATE_ERROR)?
            .needed_for(generation)
        {
            return Ok(());
        }
        let active = matches!(self.lock()?.phase, Phase::Playing | Phase::Interval);
        if !active {
            return Ok(());
        }
        let revision = self.platform.display_revision();
        let (sequence, observed) = self.observe_playback_displays(revision);
        self.displays
            .lock()
            .map_err(|_| STATE_ERROR)?
            .observe(generation, revision, sequence, observed);
        Ok(())
    }
    /// Rejects enumeration that straddled a native invalidation instead of publishing already-known stale coordinates.
    fn observe_playback_displays(
        &self,
        revision: u64,
    ) -> (u64, Result<Vec<crate::macro_format::Display>, String>) {
        let sequence = self
            .display_observation_sequence
            .fetch_add(GENERATION_STEP, Ordering::AcqRel);
        let observed = self.platform.playback_displays();
        if revision != self.platform.display_revision() {
            return (sequence, Err(UNVERIFIABLE.into()));
        }
        (sequence, observed)
    }
    /// Resolves the indexed saved event just before native injection; repeats reuse references, never desktop destinations.
    pub(super) fn resolve_playback_event(
        &self,
        index: usize,
        kind: &EventKind,
    ) -> Result<(EventKind, Option<u64>), String> {
        let (generation, document) = {
            let state = self.lock()?;
            (state.generation, state.playback.clone())
        };
        let revision = self.platform.display_revision();
        let Some(document) = document else {
            return Ok((kind.clone(), None));
        };
        let event = document.events.get(index).ok_or(STATE_ERROR)?;
        let mapped = self
            .displays
            .lock()
            .map_err(|_| STATE_ERROR)?
            .resolve(generation, revision, event, kind)?;
        Ok((mapped, event.display.as_ref().map(|_| revision)))
    }
}
