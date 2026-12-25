//! The store's change marker as the periodic jobs read it (CONTRACT-patch-0.6.1 item 6).
//!
//! A job reads the marker first and works only when the part it follows has moved since its last successful run. Each
//! record keeps the marker the run began at and a pending horizon (decided 28 Nov, after the second implementation): the
//! writers in flight when the marker was read. A sequence moves at `nextval`, before its writer commits, so a change
//! of a writer still open at the marker's read may be counted and not yet visible. While such a horizon is pending, an
//! unchanged marker makes the job work once more when those writers have finished, then nothing until the next move.
//!
//! Without a marker (the store answers `Unsupported`, or a read fails) the job works on every tick, as before 0.6.1.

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

/// What a job's last successful run saw: the marker it began at and the horizon of the writers in flight then.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seen {
    marker: ChangeMarker,
    horizon: Option<u64>,
}

/// The state of one job.
pub(crate) type Slot = Mutex<Option<Seen>>;

/// The slots of the periodic jobs that read the marker.
#[derive(Default)]
pub(crate) struct Marks {
    /// The catalogue view's last build.
    pub(crate) catalog: Slot,
    /// The generic words of the index thread.
    pub(crate) generic: Slot,
    /// The value counts of the index thread (the counts follow both parts of the marker, but their own refresh moves
    /// neither: `n_cells` is derived).
    pub(crate) counts: Slot,
    /// The find answers.
    pub(crate) find: Slot,
    /// The takeover lists.
    pub(crate) takeover: Slot,
    /// The series overviews.
    pub(crate) series: Slot,
    /// The object index.
    pub(crate) index: Slot,
    /// What points at each class (`links`, read by a request).
    pub(crate) links: Slot,
}

/// What a run records once it has worked: the marker it began at and the writers in flight when it was read. A `None`
/// marker (no marker from the store) records nothing: the job then works on every tick.
pub(crate) struct Recording {
    marker: Option<ChangeMarker>,
    horizon: Option<u64>,
}

impl Recording {
    /// Records the run in `slot`.
    pub(crate) fn record(self, slot: &Slot) {
        if let Some(marker) = self.marker {
            *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(Seen { marker, horizon: self.horizon });
        }
    }
}

/// Whether the part of the marker `follow` names moved between `seen` and `now`.
fn moved_since(seen: &ChangeMarker, now: &ChangeMarker, follow: Follow) -> bool {
    match follow {
        Follow::Catalogue => seen.catalogue != now.catalogue,
        Follow::Writes => seen.writes != now.writes,
        Follow::Both => seen.catalogue != now.catalogue || seen.writes != now.writes,
    }
}

/// The tick of a job: `Some` when it must work now (then call [`Recording::record`] after the work), `None` when there
/// is nothing to do this tick. A store that cannot give a marker, or fails to, makes every tick work (not recorded).
pub(crate) fn tick(slot: &Slot, store: &dyn Store, follow: Follow) -> Option<Recording> {
    let Ok(now) = store.change_marker() else { return Some(Recording { marker: None, horizon: None }) };
    // Read right after the marker and before any work of this tick.
    let Ok(horizon) = store.writers_in_flight() else { return Some(Recording { marker: None, horizon: None }) };
    let work = Recording { marker: Some(now), horizon };
    let seen = *slot.lock().unwrap_or_else(|p| p.into_inner());
    let Some(seen) = seen else { return Some(work) };
    if moved_since(&seen.marker, &now, follow) {
        return Some(work);
    }
    match seen.horizon {
        None => None,
        Some(h) => match store.writers_finished(h) {
            Ok(true) => Some(work),
            Ok(false) => None,
            Err(_) => Some(Recording { marker: None, horizon: None }),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_picks_the_part() {
        let a = ChangeMarker { catalogue: 1, writes: 1 };
        let c = ChangeMarker { catalogue: 2, writes: 1 };
        let w = ChangeMarker { catalogue: 1, writes: 2 };
        assert!(moved_since(&a, &c, Follow::Catalogue) && !moved_since(&a, &w, Follow::Catalogue));
        assert!(moved_since(&a, &w, Follow::Writes) && !moved_since(&a, &c, Follow::Writes));
        assert!(moved_since(&a, &c, Follow::Both) && moved_since(&a, &w, Follow::Both));
    }
}
