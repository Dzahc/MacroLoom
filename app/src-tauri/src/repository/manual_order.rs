//! Versioned library ordering independent of macro documents and filenames.
use super::{
    property_save::StagedFile, read_bounded, sorted_summaries, Inner, LibraryState, Repository,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;

/// Non-JSON metadata filename, deliberately excluded from macro discovery.
pub const ORDER_FILE: &str = ".macroloom-order";
/// Supported ordering metadata version; independent of macro format versions.
pub const ORDER_VERSION: u32 = 1;
/// Timed toast for partial success; macro operations themselves remain committed.
pub const ORDER_WARNING: &str = "Library order couldn't be saved. Order may change after restart.";
/// Timed startup warning; damaged metadata remains available for recovery.
pub const ORDER_DAMAGED: &str = "Library order couldn't be loaded. Showing newest first; damaged order data will be preserved before repair.";
/// Unavailable repository mutation, also enforced at the native session boundary.
pub const ORDER_UNAVAILABLE: &str = "Library reordering is unavailable";
const INVALID_ORDER: &str = "Order must contain every loaded macro ID exactly once";
const INVALID_VERSION: &str = "Unsupported library order version";
const BACKUP_PREFIX: &str = ".macroloom-order-recovery";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
/// Independently validated persistent sequence; stale/duplicate IDs are reconciled at startup.
struct OrderDocument {
    schema_version: u32,
    ids: Vec<String>,
}

/// Decodes bounded metadata and validates version and canonical macro identities.
fn decode(bytes: &[u8]) -> Result<Vec<String>, String> {
    let document: OrderDocument =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if document.schema_version != ORDER_VERSION {
        return Err(INVALID_VERSION.into());
    }
    for id in &document.ids {
        let parsed = uuid::Uuid::parse_str(id).map_err(|error| error.to_string())?;
        if parsed.to_string() != *id {
            return Err(INVALID_ORDER.into());
        }
    }
    Ok(document.ids)
}

/// Returns all loaded summaries in saved relative order, appending discovered entries oldest first.
pub(super) fn summaries(inner: &Inner) -> Vec<super::MacroSummary> {
    let Some(ids) = &inner.order else {
        return sorted_summaries(&inner.entries);
    };
    let mut remaining = sorted_summaries(&inner.entries);
    remaining.sort_by(|left, right| {
        inner.entries[&left.id]
            .created_ms
            .cmp(&inner.entries[&right.id].created_ms)
            .then_with(|| left.id.cmp(&right.id))
    });
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for id in ids {
        if seen.insert(id) {
            if let Some(entry) = inner.entries.get(id) {
                result.push(entry.summary.clone());
            }
        }
    }
    result.extend(
        remaining
            .into_iter()
            .filter(|entry| !seen.contains(&entry.id)),
    );
    result
}

impl Repository {
    /// Reads ordering before progressive discovery; missing data migrates and damaged data warns without hiding macros.
    pub(super) fn load_order(&self) {
        let path = self.directory.join(ORDER_FILE);
        let result = match fs::metadata(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return,
            _ => read_bounded(&path)
                .map_err(|error| error.message)
                .and_then(|bytes| decode(&bytes)),
        };
        if let Ok(mut inner) = self.lock() {
            match result {
                Ok(ids) => inner.order = Some(ids),
                Err(_) => {
                    inner.damaged_order = true;
                    inner.state.order_warnings.push(ORDER_DAMAGED.into());
                }
            }
        }
    }

    /// Freezes the reconciled baseline once discovery finishes; only readable/missing metadata migrates automatically.
    pub(super) fn finish_order_discovery(&self) {
        let writable = match self.lock() {
            Ok(mut inner) => {
                inner.order = Some(
                    inner
                        .state
                        .macros
                        .iter()
                        .map(|entry| entry.id.clone())
                        .collect(),
                );
                inner.state.writable && !inner.damaged_order
            }
            Err(_) => false,
        };
        if writable {
            self.persist_current_order();
        }
    }

    /// Persists the current effective order after a successful macro operation; failure only appends a toast diagnostic.
    pub(super) fn persist_current_order(&self) {
        let ids = match self.lock() {
            Ok(mut inner) => {
                let ids: Vec<_> = inner
                    .state
                    .macros
                    .iter()
                    .map(|entry| entry.id.clone())
                    .collect();
                inner.order = Some(ids.clone());
                ids
            }
            Err(_) => return,
        };
        if self.write_order(&ids).is_err() {
            if let Ok(mut inner) = self.lock() {
                inner.state.order_warnings.push(ORDER_WARNING.into());
                inner.state.revision += 1;
            }
        }
    }

    /// Commits one complete permutation; no-op requests perform no I/O. Failed writes retain the previous visible order.
    /// The caller runs on a worker under session mutation exclusion; pending snapshots block competing repository writes.
    pub fn reorder(
        &self,
        ids: &[String],
        mut publish: impl FnMut(LibraryState),
    ) -> Result<LibraryState, String> {
        if !self.begin_reorder(ids)? {
            return self.snapshot();
        }
        self.publish(&mut publish);
        let result = self.write_order(ids);
        {
            let mut inner = self.lock()?;
            if result.is_ok() {
                inner.order = Some(ids.to_vec());
                inner.state.macros = summaries(&inner);
            }
            inner.state.reordering = false;
            inner.state.revision += 1;
        }
        self.publish(&mut publish);
        result.map_err(|error| format!("{ORDER_WARNING} {error}"))?;
        self.snapshot()
    }

    /// Validates an external full permutation and reserves a non-no-op reorder under the short metadata lock.
    fn begin_reorder(&self, ids: &[String]) -> Result<bool, String> {
        let mut inner = self.lock()?;
        if inner.state.loading
            || !inner.state.writable
            || inner.state.deleting.is_some()
            || inner.state.reordering
        {
            return Err(ORDER_UNAVAILABLE.into());
        }
        let unique: HashSet<_> = ids.iter().collect();
        if ids.len() != inner.entries.len()
            || unique.len() != ids.len()
            || ids.iter().any(|id| !inner.entries.contains_key(id))
        {
            return Err(INVALID_ORDER.into());
        }
        if ids
            .iter()
            .eq(inner.state.macros.iter().map(|entry| &entry.id))
        {
            return Ok(false);
        }
        inner.state.reordering = true;
        inner.state.revision += 1;
        Ok(true)
    }

    /// Atomically replaces metadata, deliberately overwriting external changes after preserving any damaged bytes.
    fn write_order(&self, ids: &[String]) -> Result<(), String> {
        self.preserve_damaged_order()?;
        let bytes = serde_json::to_vec(&OrderDocument {
            schema_version: ORDER_VERSION,
            ids: ids.to_vec(),
        })
        .map_err(|error| error.to_string())?;
        let staged = StagedFile::write(&self.directory, &bytes).map_err(|error| error.message)?;
        staged
            .commit(&self.directory.join(ORDER_FILE))
            .map_err(|error| error.message)?;
        if let Ok(mut inner) = self.lock() {
            inner.damaged_order = false;
        }
        Ok(())
    }

    /// Saves damaged metadata to an exclusive, flushed recovery file before permitting replacement; read/backup errors abort repair.
    fn preserve_damaged_order(&self) -> Result<(), String> {
        let path = self.directory.join(ORDER_FILE);
        let mut original = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.to_string()),
        };
        if read_bounded(&path).is_ok_and(|bytes| decode(&bytes).is_ok()) {
            return Ok(());
        }
        let backup = self
            .directory
            .join(format!("{BACKUP_PREFIX}-{}.bak", uuid::Uuid::new_v4()));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(backup)
            .map_err(|error| error.to_string())?;
        std::io::copy(&mut original, &mut file)
            .and_then(|_| file.sync_all())
            .map_err(|error| error.to_string())
    }
}
