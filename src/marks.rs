//! The store's change marker as the periodic jobs read it (CONTRACT-patch-0.6.1 item 6, decided 28 Nov).
//!
//! A job reads the marker first and works only when the part it follows has moved since its last run. The marker is
//! read before the job reads anything, and recorded only after the job's work succeeded, so a write that lands during
//! a run is seen by the next tick. Without a marker (the store answers `Unsupported`, or the read fails) the job works
//! as it did before 0.6.1.

use std::sync::Mutex;

use datumesh_store::{ChangeMarker, Store};

/// The parts of the marker a job follows (see the store's `ChangeMarker`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Follow {
    /// The catalogue: entries, descriptors, listings, listed hosts, bindings and dictionary values.
    Catalogue,
    /// The writes of receipts, cells and versions.
    Writes,
    /// Either of the two.
    Both,
}

/// The marker a job's last successful run read before it began.
pub(crate) type Slot = Mutex<Option<ChangeMarker>>;

/// The slots of the periodic jobs that read the marker.
#[derive(Default)]
pub(crate) struct Marks {
    /// The catalogue view's last build.
    pub(crate) catalog: Slot,
    /// The generic words of the index thread.
    pub(crate) generic: Slot,
    /// The value counts of the index thread.
    pub(crate) counts: Slot,
    /// The find answers.
    pub(crate) find: Slot,
    /// The takeover lists.
    pub(crate) takeover: Slot,
    /// The series overviews.
    pub(crate) series: Slot,
    /// The object index.
    pub(crate) index: Slot,
}

impl Marks {
    /// The slots at the mesh's start. The value counts start as current at the marker the store has then: they are
    /// refreshed when the catalogue moves, and on the first pass only when `DATUMESH_VALUE_COUNTS_SECS` has passed since
    /// the start and the marker moved (CONTRACT-patch-0.6.1 item 6; the counts' first run is not forced by a restart).
    pub(crate) fn at_start(store: &dyn Store) -> Marks {
        let m = Marks::default();
        seen(&m.counts, read(store));
        m
    }
}

/// The store's marker now; `None` when the store has none (`Unsupported`) or the read fails.
pub(crate) fn read(store: &dyn Store) -> Option<ChangeMarker> {
    store.change_marker().ok()
}

/// Whether a job must work: when there is no marker, when the job never ran, or when the part it follows moved.
pub(crate) fn moved(slot: &Slot, now: Option<ChangeMarker>, follow: Follow) -> bool {
    let Some(now) = now else { return true };
    let Some(seen) = *slot.lock().unwrap_or_else(|p| p.into_inner()) else { return true };
    match follow {
        Follow::Catalogue => seen.catalogue != now.catalogue,
        Follow::Writes => seen.writes != now.writes,
        Follow::Both => seen.catalogue != now.catalogue || seen.writes != now.writes,
    }
}

/// Records the marker `now` (read before the run) as the one the job's last successful run saw.
pub(crate) fn seen(slot: &Slot, now: Option<ChangeMarker>) {
    if let Some(m) = now {
        *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(m);
    }
}
