//! Bound read-only work per manager across listing, discovery, details and probes.
//! The serial operation queue is independent of cancelled catalogue reads.
use super::{CatalogError, ManagerKind, PackageSummary};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// An absent manager answers with `Ok(None)`. An installed one may fail.
type Answer = Result<Option<Vec<PackageSummary>>, CatalogError>;
pub(super) type Job<'a> = Box<dyn FnOnce() -> Answer + Send + 'a>;

pub(super) fn job<'a>(run: impl FnOnce() -> Answer + Send + 'a) -> Job<'a> {
    Box::new(run)
}

#[derive(Default)]
pub(super) struct QuerySlots {
    active: Mutex<BTreeSet<ManagerKind>>,
    changed: Condvar,
}

pub(super) struct Slot<'a> {
    queries: &'a QuerySlots,
    kind: ManagerKind,
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.queries
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.kind);
        self.queries.changed.notify_all();
    }
}

impl QuerySlots {
    pub(super) fn acquire(
        &self,
        kind: ManagerKind,
        cancelled: Option<&AtomicBool>,
    ) -> Result<Slot<'_>, CatalogError> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if cancelled.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                return Err(CatalogError::Cancelled);
            }
            if active.insert(kind) {
                return Ok(Slot {
                    queries: self,
                    kind,
                });
            }
            // A replaced search can stop waiting without a slow manager
            // having to finish a different query first.
            active = if cancelled.is_some() {
                self.changed
                    .wait_timeout(active, Duration::from_millis(100))
                    .unwrap_or_else(|e| e.into_inner())
                    .0
            } else {
                self.changed.wait(active).unwrap_or_else(|e| e.into_inner())
            };
        }
    }

    /// Distinct managers run in parallel. Collect in input order and keep
    /// a stopped worker's failure local to that manager.
    pub(super) fn gather(
        &self,
        jobs: Vec<(ManagerKind, Job<'_>)>,
        cancelled: Option<&AtomicBool>,
    ) -> Vec<(ManagerKind, Answer)> {
        std::thread::scope(|scope| {
            let handles: Vec<_> = jobs
                .into_iter()
                .map(|(kind, run)| {
                    let handle = scope.spawn(move || {
                        let _slot = self.acquire(kind, cancelled)?;
                        run()
                    });
                    (kind, handle)
                })
                .collect();
            handles
                .into_iter()
                .map(|(kind, handle)| {
                    let answer = handle.join().unwrap_or_else(|_| {
                        Err(CatalogError::Failed(format!(
                            "{} worker stopped",
                            kind.as_str()
                        )))
                    });
                    (kind, answer)
                })
                .collect()
        })
    }
}
