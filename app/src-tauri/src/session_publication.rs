//! Ordered session-to-presentation delivery across status and command workers.
use crate::session::Snapshot;
use std::sync::{mpsc, Arc, Mutex};

const PUBLICATION_UNAVAILABLE: &str = "Session publication is unavailable; restart MacroLoom.";

#[derive(Default)]
/// Serializes snapshot delivery and drops delayed/duplicate revisions before they can change native presentation.
pub struct Publications {
    revision: Mutex<Option<u64>>,
}
impl Publications {
    /// Orders a newer snapshot and short state preparation; `deliver` must never perform IPC, wait on a consumer, or reenter the gate.
    pub fn send(&self, snapshot: Snapshot, deliver: impl FnOnce(Snapshot)) -> Result<(), String> {
        let mut revision = self.revision.lock().map_err(|_| PUBLICATION_UNAVAILABLE)?;
        if revision.is_some_and(|current| snapshot.revision <= current) {
            return Ok(());
        }
        *revision = Some(snapshot.revision);
        deliver(snapshot);
        Ok(())
    }
}

/// Owns the external status sink so command and playback workers can publish independently.
pub struct Delivery<T> {
    pending: Arc<Mutex<Option<T>>>,
    wake: mpsc::SyncSender<()>,
}

impl<T: Send + 'static> Delivery<T> {
    /// Starts one sink worker with one pending value; producers never wait for external delivery.
    pub fn new(mut deliver: impl FnMut(T) + Send + 'static) -> Self {
        const WAKE_CAPACITY: usize = 1;
        let pending = Arc::new(Mutex::new(None));
        let receiving = pending.clone();
        let (wake, receiver) = mpsc::sync_channel(WAKE_CAPACITY);
        std::thread::spawn(move || {
            while receiver.recv().is_ok() {
                let snapshot = match receiving.lock() {
                    Ok(mut pending) => pending.take(),
                    Err(_) => break,
                };
                // No publication/session/mailbox lock survives the external sink call.
                if let Some(snapshot) = snapshot {
                    deliver(snapshot);
                }
            }
        });
        Self { pending, wake }
    }

    /// Replaces pending display state without frontend acknowledgement; callers order revisions before enqueueing. A stopped sink returns an error.
    pub fn send(&self, snapshot: T) -> Result<(), String> {
        *self.pending.lock().map_err(|_| PUBLICATION_UNAVAILABLE)? = Some(snapshot);
        match self.wake.try_send(()) {
            Ok(()) | Err(mpsc::TrySendError::Full(())) => Ok(()),
            Err(mpsc::TrySendError::Disconnected(())) => Err(PUBLICATION_UNAVAILABLE.into()),
        }
    }
}
