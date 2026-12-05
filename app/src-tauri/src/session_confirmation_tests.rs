//! Confirmation lifetime regressions through session commands with real concurrent status refreshes.
use super::*;

const CONTENTION_ATTEMPTS: usize = 10_000;

#[test]
/// A submission rejected by an occupied transition never runs disk work or releases the mounted dialog's reservation.
fn busy_assignment_submission_retains_confirmation_without_running_mutation() {
    let session = Session::new(Arc::new(Desktop::default()));
    session.confirmation(CONFIRMATION_OWNER, true).unwrap();
    let invoked = AtomicBool::new(false);
    let (sent, completed) = std::sync::mpsc::sync_channel(1);
    let result = std::thread::scope(|scope| {
        // Preview holds the same transition used by the status worker while submission runs on its command worker.
        session
            .preview(|| {
                scope.spawn(|| {
                    let result: Result<(), String> =
                        session.assign_confirmed(CONFIRMATION_OWNER, || {
                            invoked.store(true, Ordering::Release);
                            Err(REJECTED.into())
                        });
                    sent.send(result).unwrap();
                });
                Ok(completed.recv_timeout(TEST_DEADLINE))
            })
            .unwrap()
    })
    .expect("Busy submission must return before the transition is released");
    assert_eq!(result, Err(ACTIVE_SESSION.into()));
    assert!(!invoked.load(Ordering::Acquire));
    let snapshot = session.refresh().unwrap();
    assert!(!snapshot.can_record && !snapshot.can_play);
    assert!(session.start_request().unwrap().is_none());
    session.confirmation(CONFIRMATION_OWNER, false).unwrap();
    assert!(session.refresh().unwrap().can_record);
}

#[test]
/// Failed assignment submissions racing the status worker keep starts excluded until the mounted dialog acknowledges them.
fn assignment_failures_during_status_refresh_retain_dialog_exclusion() {
    let session = Session::new(Arc::new(Desktop::default()));
    session.confirmation(CONFIRMATION_OWNER, true).unwrap();
    let running = AtomicBool::new(true);
    let retained = std::thread::scope(
        // Runs real refresh and submit commands concurrently, without substituting locking or ownership logic.
        |scope| {
            scope.spawn(
                // Models periodic status observation while the confirmation remains mounted.
                || {
                    while running.load(Ordering::Acquire) {
                        session.refresh().unwrap();
                    }
                },
            );
            let mut retained = true;
            for _ in 0..CONTENTION_ATTEMPTS {
                let result: Result<(), String> = session.assign_confirmed(
                    CONFIRMATION_OWNER,
                    // Models an unsuccessful disk operation without changing the real modal owner.
                    || Err(REJECTED.into()),
                );
                assert!(result.is_err());
                let snapshot = session.refresh().unwrap();
                if snapshot.can_record
                    || snapshot.can_play
                    || session.start_request().unwrap().is_some()
                {
                    retained = false;
                    break;
                }
            }
            running.store(false, Ordering::Release);
            retained
        },
    );
    assert!(
        retained,
        "Failed submission released the mounted dialog's start exclusion"
    );
    session.confirmation(CONFIRMATION_OWNER, false).unwrap();
    assert!(session.refresh().unwrap().can_record);
}
