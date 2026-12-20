//! Following the writes of other processes (0.7.1, the stale read).
//!
//! A long-lived mesh holds answers in memory: the engine's memo, the latest answers of stored cells
//! ([`crate::mesh`]'s `Latest`) and the encoded whole-slice bodies at a past asof. It is told of its own writes
//! (`Inner::version_added`), but in production the feeds are other processes (`datumesh-mesh publish-stored`)
//! writing the same database, and nothing told the mesh of theirs: it kept answering what it had in memory.
//!
//! So before every request that reaches the engine or those caches, the mesh reads the store's order-number
//! horizon ([`Store::seq_horizon`]: every version with an order number at or below it is committed) and compares
//! it with the horizon its memory has caught up with ("seen"). When it moved and the versions in between are not
//! all versions this process told itself of, the caches are cleared (after the read: every version at or below
//! the horizon is then behind the clear) and seen moves to it. The engine is then told
//! ([`datumesh_engine::Engine::memo_known_through`]) so that what a request computes is born no later than seen.
//!
//! A horizon of 0 (PostgreSQL: a writer of the database is in flight; or an empty store) or a failed read says
//! nothing of what was committed since: the caches are cleared and seen does not move, so the next horizon above
//! seen clears again, except that when the store can tell ([`Store::seq_taken`], read only then) that no order
//! number has been taken since seen, an open writer has written nothing yet and nothing is cleared. Seen only moves up, and only to a horizon read before the clear that covers it.
//!
//! Own writes: `Inner::version_added` records the order number of the cell's latest version, read before the
//! engine is told; when every order number in (seen, horizon] is one of those, the memo knows them all and seen
//! moves without a clear.
//!
//! Concurrent requests share reads ([`Follow::caught_up`]): a request waits for one read of the horizon that began
//! after it arrived (every write committed before it arrived is then at or below that horizon), so a burst of
//! requests costs about two reads, not one each.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use datumesh_store::Store;

/// The told order numbers kept at most; beyond, they are dropped (the next move of the horizon then clears).
const TOLD_MAX: usize = 100_000;

#[derive(Default)]
struct State {
    /// The horizon the caches have caught up with; `None` until the first request.
    seen: Option<i64>,
    /// Order numbers above `seen` of versions this process wrote and told itself of.
    told: BTreeSet<i64>,
}

/// What the mesh has caught up with (see the module documentation).
#[derive(Default)]
pub(crate) struct Follow {
    state: Mutex<State>,
    /// The reads begun, numbered from 1.
    started: AtomicU64,
    /// The number of the last read begun that completed.
    done: AtomicU64,
    /// One read at a time; the others wait here for it.
    leader: tokio::sync::Mutex<()>,
}

impl Follow {
    /// Waits until a catch-up begun after this call has completed, running `read` (one blocking catch-up, on a
    /// thread of the pool; `None` when it could not run) when no other request is running one. False when the read
    /// could not run.
    pub(crate) async fn caught_up<F>(self: &Arc<Self>, read: impl FnOnce() -> F) -> bool
    where
        F: std::future::Future<Output = Option<()>>,
    {
        let ticket = self.started.load(Ordering::SeqCst);
        let _leader = self.leader.lock().await;
        if self.done.load(Ordering::SeqCst) > ticket {
            return true;
        }
        let n = self.started.fetch_add(1, Ordering::SeqCst) + 1;
        let ran = read().await.is_some();
        if ran {
            self.done.store(n, Ordering::SeqCst);
        }
        ran
    }

    /// Reads the store's horizon (outside the lock), then under the lock decides: `clear` runs when the caches
    /// must forget, and `known_through` is given the order number the memo is known through afterwards. True when
    /// it cleared.
    pub(crate) fn catch_up(&self, store: &dyn Store, clear: impl FnOnce(), known_through: impl FnOnce(i64)) -> bool {
        let h = store.seq_horizon().ok().filter(|h| *h > 0);
        let taken = if h.is_none() { store.seq_taken().ok().flatten() } else { None };
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let Some(h) = h else {
            // Not known (a writer is in flight, or the read failed). A sequence's last value is seen at once,
            // outside any transaction: when no number was taken since seen, nobody wrote a version, so nothing
            // is cleared. Otherwise clear, and seen stays where it was (never a horizon a writer may pass).
            if let (Some(t), Some(seen)) = (taken, s.seen) {
                if t <= seen {
                    known_through(seen);
                    return false;
                }
            }
            clear();
            known_through(s.seen.unwrap_or(0));
            return true;
        };
        match s.seen {
            // Read by a request that began before another moved seen past it: already caught up.
            Some(seen) if h <= seen => {
                known_through(seen);
                false
            }
            Some(seen) if s.told.range(seen + 1..=h).count() as i64 == h - seen => {
                s.seen = Some(h);
                s.told = s.told.split_off(&(h + 1));
                known_through(h);
                false
            }
            _ => {
                clear();
                s.seen = Some(h);
                s.told = s.told.split_off(&(h + 1));
                known_through(h);
                true
            }
        }
    }

    /// This process wrote a version with order number `seq` and told the engine and the caches of it (the number
    /// read before the telling).
    pub(crate) fn told(&self, seq: i64) {
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if s.seen.is_some_and(|seen| seq <= seen) {
            return;
        }
        if s.told.len() >= TOLD_MAX {
            s.told.clear();
        }
        s.told.insert(seq);
    }
}
