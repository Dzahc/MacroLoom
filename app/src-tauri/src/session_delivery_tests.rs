//! Delivery behavior through the status boundary, with a deliberately stalled external consumer.

use super::*;
use crate::session_publication::Delivery;
use std::sync::mpsc;
const PROGRESS_UPDATES: usize = 64;
const RETAINED_FAILURE: &str = "Playback failed in minimized delivery fixture";

#[test]
/// A stalled sink receives the newest complete error state after recovery, dropping intermediate progress and stale revisions.
fn stalled_delivery_coalesces_progress_and_retains_latest_failure() {
    let session = Session::new(Arc::new(Desktop::default()));
    let initial = session.snapshot().expect("Initial snapshot");
    let stale = initial.clone();
    let (entered, receiving) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let (delivered, observed) = mpsc::channel();
    let mut first = Some(released);
    let delivery = Delivery::new(move |snapshot: Snapshot| {
        if let Some(released) = first.take() {
            entered.send(()).expect("First delivery entered");
            released.recv().expect("External consumer recovers");
        }
        delivered.send(snapshot).expect("Snapshot observer");
    });
    let gate = crate::session_publication::Publications::default();
    gate.send(initial, |snapshot| {
        delivery.send(snapshot).expect("Initial enqueue")
    })
    .expect("First revision");
    receiving
        .recv_timeout(TEST_DEADLINE)
        .expect("Stalled consumer");
    for _ in 0..PROGRESS_UPDATES {
        let progress = session.refresh().expect("Progress snapshot");
        gate.send(progress, |snapshot| {
            delivery.send(snapshot).expect("Progress enqueue")
        })
        .expect("Ordered progress");
    }
    session.report(RETAINED_FAILURE.into());
    let terminal = session.snapshot().expect("Retained failure");
    let revision = terminal.revision;
    gate.send(terminal, |snapshot| {
        delivery.send(snapshot).expect("Terminal enqueue")
    })
    .expect("Ordered terminal state");
    gate.send(stale, |snapshot| {
        delivery.send(snapshot).expect("Stale enqueue")
    })
    .expect("Stale revision rejected");
    release.send(()).expect("Recover consumer");
    observed
        .recv_timeout(TEST_DEADLINE)
        .expect("In-flight initial state");
    let latest = observed.recv_timeout(TEST_DEADLINE).expect("Latest state");
    assert_eq!(latest.revision, revision);
    assert_eq!(latest.message, RETAINED_FAILURE);
}

#[test]
/// A stalled external status consumer cannot hold a publishing command until frontend acknowledgement.
fn stalled_status_consumer_does_not_block_publication() {
    let session = Session::new(Arc::new(Desktop::default()));
    let snapshot = session.snapshot().expect("Public snapshot");
    let (entered, receiving) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let delivery = Arc::new(Delivery::new(move |_| {
        entered.send(()).expect("Consumer started");
        released.recv().expect("Consumer released");
    }));
    let sending = delivery.clone();
    let (sent, completed) = mpsc::channel();
    let worker = std::thread::spawn(move || sent.send(sending.send(snapshot)));
    receiving
        .recv_timeout(TEST_DEADLINE)
        .expect("Consumer is stalled");
    let result = completed.recv_timeout(TEST_DEADLINE);
    release.send(()).expect("Unblock fixture before asserting");
    worker
        .join()
        .expect("Publishing worker")
        .expect("Worker result");
    assert!(
        result.is_ok(),
        "Publication waited for the stalled status consumer"
    );
}
