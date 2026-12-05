//! Exit coordination with library mutations and acknowledged native resource shutdown.
use super::*;

impl Session {
    /// Gates editor creation/submission atomically against Close/start, retaining the editor's typed validation result.
    /// The callback may only update the short-lived editor interlock, never perform disk/UI work or reenter Session.
    /// Successful actions acknowledge interruption; outer errors reject ownership before executing the callback.
    pub fn editor_operation<R, E>(
        &self,
        operation: impl FnOnce() -> Result<R, E>,
    ) -> Result<Result<R, E>, String> {
        let _transition = self.transition.try_lock().map_err(|_| ACTIVE_SESSION)?;
        let mut state = self.lock()?;
        if !start_available(&state) || state.rename_saving || state.deferred_start {
            return Err(ACTIVE_SESSION.into());
        }
        let result = operation();
        if result.is_ok() {
            acknowledge_interruption(&mut state);
            state.can_record = false;
        }
        drop(state);
        self.publish()?;
        Ok(result)
    }
    /// Attempts final native teardown only after all session/mutation work and saving completed; failure waits for explicit Retry/F8.
    /// Returns true only when exit is safe. Never blocks a UI callback: callers use a worker.
    pub fn finish_exit(&self) -> Result<bool, String> {
        let Ok(_transition) = self.transition.try_lock() else {
            return Ok(false);
        };
        if !exit_available(&*self.lock()?) {
            return Ok(false);
        }
        if let Err(error) = self.platform.shutdown() {
            self.cleanup_error(format!("{EXIT_CLEANUP_FAILED} {error}"))?;
            self.publish()?;
            return Ok(false);
        }
        Ok(true)
    }
    /// Captures close cleanup ownership without turning repeated native Close into explicit cleanup Retry.
    pub(crate) fn close_cleanup(&self) -> Result<StopRequest, String> {
        Ok(StopRequest {
            generation: self.lock()?.generation,
        })
    }
    /// Executes a confirmed file mutation under session/operation exclusion; Close waits for its result and failure cancels exit.
    /// The supplied disk operation runs on its caller's worker without holding session state.
    pub fn mutate_confirmed<R>(
        &self,
        owner: Option<&str>,
        operation: impl FnOnce() -> Result<R, String>,
    ) -> Result<R, String> {
        self.confirmed_operation(owner, false, operation)
    }
    /// Keeps reassignment's modal owner until explicit acknowledgement, including when a successful commit reply is lost.
    pub fn assign_confirmed<R>(
        &self,
        owner: &str,
        operation: impl FnOnce() -> Result<R, String>,
    ) -> Result<R, String> {
        self.confirmed_operation(Some(owner), true, operation)
    }
    /// Transfers one confirmed owner under a single transition guard; early rejection leaves the dialog reservation untouched.
    fn confirmed_operation<R>(
        &self,
        owner: Option<&str>,
        retain_dialog: bool,
        operation: impl FnOnce() -> Result<R, String>,
    ) -> Result<R, String> {
        let _transition = self.transition.try_lock().map_err(|_| ACTIVE_SESSION)?;
        let reservation = self.begin_confirmed_mutation(owner, &_transition)?;
        let result = operation();
        self.finish_confirmed_mutation(owner, retain_dialog, result.is_ok(), reservation)?;
        if let Err(error) = self.idle_shortcuts() {
            self.report(error);
        }
        self.publish()?;
        result
    }
    /// Retires mutation ownership; assignment retains its reservation until acknowledgement unless a successful main Close already owns exit.
    fn finish_confirmed_mutation(
        &self,
        owner: Option<&str>,
        retain_dialog: bool,
        success: bool,
        reservation: Box<dyn Send>,
    ) -> Result<(), String> {
        let mut state = self.lock()?;
        state.deleting = false;
        if !success {
            state.close_requested = false;
        }
        if retain_dialog && !state.close_requested {
            state.confirmation = Some(reservation);
            state.confirmation_owner = owner.map(str::to_owned);
        }
        Ok(())
    }
    /// Validates owner/lifecycle eligibility before transferring a reservation and marking disk work in the same state transaction.
    /// The caller's transition guard prevents starts/refreshes from intervening; rejection retains any existing modal ownership.
    fn begin_confirmed_mutation(
        &self,
        owner: Option<&str>,
        _transition: &std::sync::MutexGuard<'_, ()>,
    ) -> Result<Box<dyn Send>, String> {
        let mut state = self.lock()?;
        if !confirmed_mutation_available(&state, owner) {
            return Err(ACTIVE_SESSION.into());
        }
        let reservation = match state.confirmation.take() {
            Some(reservation) => reservation,
            None => self.platform.reserve()?,
        };
        state.confirmation_owner = None;
        state.deleting = true;
        acknowledge_interruption(&mut state);
        state.can_record = false;
        Ok(reservation)
    }
}

/// Returns whether this idle state and modal owner can begin a mutation, without transferring or releasing any reservation.
fn confirmed_mutation_available(state: &State, owner: Option<&str>) -> bool {
    state.phase == Phase::Idle
        && !state.starting
        && !state.close_requested
        && !state.deleting
        && !state.rename_saving
        && !state.deferred_start
        && state.confirmation_owner.as_deref() == owner
}

/// Invalidates unfinished Play and clears prior interruption feedback when a deliberate application operation is accepted.
pub(super) fn acknowledge_interruption(state: &mut State) {
    state.play_gesture = false;
    if state.interruption_context.take().is_some() {
        state.message = READY.into();
        state.terminal = READY.into();
    }
}

/// Selects a terminal close with no outstanding session, deletion, recording, or failed cleanup ownership.
fn exit_available(state: &State) -> bool {
    state.close_requested
        && state.phase == Phase::Idle
        && !state.starting
        && !state.deleting
        && !state.rename_saving
        && !state.cleanup_failed
        && state.capture.events.is_empty()
        && state.recording.is_none()
}
