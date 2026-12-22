//! http 0.7.1 follow-up, the open writer that writes no version (test writer's; written before the fix).
//!
//! On PostgreSQL `Store::seq_horizon` reads 0 ("unknown") while ANY transaction that has written is open in the
//! database, also one that takes no order number: a request storing a computed result (`put_computed_checked`: it
//! writes `computed_versions` and `computed_checks` in one transaction) or a check row (`put_check_if_absent`). On
//! "unknown" `Follow::catch_up` clears the whole memo and every held answer, so a second request arriving while the
//! first stores its result makes every held computed cell recompute (1+ s each).
//!
//! The fix these tests pin: the store gains `Store::seq_taken` (the highest order number taken so far, from the
//! sequence `versions_seq`, visible at once and drawn only by the trigger on `versions`; `None` when the store cannot
//! tell). When the horizon is "unknown", the mesh reads `seq_taken`: `Some(t)` with `t <= seen` means no version
//! was written since seen, and nothing is cleared. Otherwise it clears as before.
//!
//! These tests call no new API: they fail on today's code because the clear happens (the held answers are gone), not
//! because anything is missing. They are PostgreSQL only (skipped with a message when `DATABASE_URL` is not set).
//!
//! How "held, not recomputed" is read: the engine's memo size (`Mesh::engine().memo_stats().entries`). The memo holds
//! one answer per computed cell asked; a clear empties it and only a recompute fills it again. After the warm-up the
//! size is N0; a request in between must leave it at N0 or above (a clear takes it to 0 or near, and the request
//! in between, which asks a stored cell, cannot refill it), and every sample of it taken during the stress run must
//! stay at or above N0.
//!
//! The open writer here is a stand-in for "request A is storing its computed result": the mesh cannot be paused in
//! the middle of its own store, so a transaction on a separate connection runs exactly the statements of
//! `put_computed_checked` (the `computed_versions` insert of a real signed computed receipt, then its
//! `computed_checks` row) and is held open. To the database, to `seq_horizon` and to the follower it is the same thing.
//!
//! Fixture: the calculus one (`reading(site)`: N = 10, S = 30; `double(site) = reading * 2`; `all_sum(scale) =
//! sum(reading(site: *)) * scale`), published at NOW; the feed publishes at T2.

#[path = "common/calculus.rs"]
mod calculus;
mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;

use calculus::*;
use common::lite::*;
use common::pub031::{opts, T2};
use common::readpath::*;
use datumesh_core::{Cell, ReceiptBuilder};
use datumesh_http::publish::publish_stored_with;
use datumesh_http::{Config, Mesh};
use datumesh_store::pg_unstable::postgres::{Config as PgConfig, NoTls, Transaction};
use datumesh_store::{PgStore, PoolOptions, Store};
use serde_json::Value;

/// A server of its own (a mesh on a store handle of its own, rate limits off) on a fresh PostgreSQL database with the
/// calculus fixture, and the handle on the mesh to read its memo.
struct Rig {
    p: PgServed,
    mesh: Mesh,
    base: String,
    http: reqwest::Client,
    store: Arc<PgStore>,
}

impl Rig {
    async fn new() -> Option<Rig> {
        let Ok(admin) = std::env::var("DATABASE_URL") else {
            eprintln!("stale_read_071_open_writer: skipped (DATABASE_URL is not set)");
            return None;
        };
        let p = serve_pg(&admin, &whatif_lines(&calc()), None).await;
        let url = p.db_url.clone();
        let store =
            Arc::new(common::on_thread(move || PgStore::connect_with(&url, PoolOptions::new().max_size(8)).unwrap()));
        // Never dropped on a runtime thread (see `PgServed`).
        std::mem::forget(store.clone());
        let shared: Arc<dyn Store + Send + Sync> = store.clone();
        let mesh = common::bl(|| {
            let mut config = Config::new(HOST);
            config.rate.enabled = false;
            Mesh::builder(config, shared)
                .signing_key(common::key_for(HOST))
                .clock(Arc::new(FixedClock(MESH_NOW)))
                .build()
                .unwrap()
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let served = mesh.clone();
        tokio::spawn(async move {
            let _ = served.serve(listener, std::future::pending::<()>()).await;
        });
        Some(Rig { p, mesh, base: format!("http://{addr}"), http: common::client(), store })
    }

    /// (status, value) of GET `path`; the value only on a 200.
    async fn status(&self, path: &str) -> (u16, Option<String>) {
        status_of(&self.http, &self.base, path).await
    }

    /// The value of `path` once it is no longer "pending" (a job, 202), for up to 10 s.
    async fn settled(&self, path: &str) -> String {
        for _ in 0..40 {
            match self.status(path).await {
                (200, Some(v)) => return v,
                (202, _) => tokio::time::sleep(std::time::Duration::from_millis(250)).await,
                other => panic!("{path}: {other:?}"),
            }
        }
        panic!("{path} stayed pending");
    }

    /// The answers held in the engine's memo.
    fn held(&self) -> usize {
        self.mesh.engine().memo_stats().entries
    }

    /// Asks every computed cell the tests hold until the answers are in, twice (the second time they are held), and
    /// returns what the memo holds then (N0): more than one answer.
    async fn warm(&self) -> usize {
        for _ in 0..2 {
            assert_eq!(self.settled(&double("N")).await, "20");
            assert_eq!(self.settled(&double("S")).await, "60");
            assert_eq!(self.settled(&all_sum()).await, "40");
        }
        // a read that changes nothing, to be sure the follower is caught up (seen at the horizon)
        assert_eq!(self.settled(&reading("N")).await, "10");
        let n0 = self.held();
        assert!(n0 >= 3, "the memo holds the computed answers asked ({n0})");
        for _ in 0..3 {
            assert_eq!(self.settled(&double("N")).await, "20");
        }
        assert_eq!(self.held(), n0, "steady with no writer: nothing recomputed");
        n0
    }

    /// A signed computed receipt for `double(site: <site>)` (never asked of the mesh), stored (committed) and
    /// returned as what a request storing its result has in hand: (cell id, receipt hash, lineage fns).
    fn computed_result(&self, site: &str) -> Result3 {
        let (url, name, site) = (self.p.db_url.clone(), calc().double.clone(), site.to_string());
        common::on_thread(move || {
            let store = PgStore::connect_with(&url, PoolOptions::new().max_size(2)).unwrap();
            let (ns, f) = name.rsplit_once('/').unwrap();
            let fn_hash = store.resolve_name(&name, T2).unwrap().expect("bound");
            let cell = Cell {
                ns: ns.into(),
                fn_name: f.into(),
                fn_hash: fn_hash.clone(),
                args: common::args(&[("site", common::s(&site))]),
            };
            let r = ReceiptBuilder::new()
                .cell(cell.clone())
                .value(common::n("0"))
                .valid(Default::default())
                .asof(T2)
                .tx(T2)
                .issued(T2)
                .publisher(ns)
                .signer_host(HOST)
                .licence("CC0-1.0")
                .summary("Synthetic test data.")
                .sign(&common::key_for(HOST))
                .unwrap();
            let h = store.put_receipt(&common::receipt_json(&r)).unwrap();
            let out = Result3 { cell_id: cell.id(), receipt_hash: h, fn_hash };
            std::mem::forget(store);
            out
        })
    }

    /// What the feed process does: a handle of its own on the database, `publish-stored` of `lines` at T2.
    fn feed(&self, lines: &[String]) {
        let (url, lines) = (self.p.db_url.clone(), lines.to_vec());
        common::on_thread(move || {
            let uniq = unique_feed_name(&url);
            let dir = out_path(&format!("stale-ow-feed-{}-{uniq}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let f = dir.join(format!("feed-{uniq}.jsonl"));
            std::fs::write(&f, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
            let store = PgStore::connect_with(&url, PoolOptions::new().max_size(2)).unwrap();
            let key = common::key_for(HOST);
            publish_stored_with(&store, &key, HOST, &[HOST.to_string()], &f, &opts(T2))
                .unwrap_or_else(|e| panic!("feed refused: {e}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::mem::forget(store);
        });
    }
}

struct Result3 {
    cell_id: String,
    receipt_hash: String,
    fn_hash: String,
}

async fn status_of(http: &reqwest::Client, base: &str, path: &str) -> (u16, Option<String>) {
    let r = http.get(format!("{base}{path}")).send().await.unwrap();
    let status = r.status().as_u16();
    let v: Value = serde_json::from_slice(&r.bytes().await.unwrap()).unwrap_or(Value::Null);
    (status, v["receipt"]["value"].as_str().map(str::to_string))
}

fn reading(site: &str) -> String {
    format!("/cell/{}?site={site}", calc().reading)
}
fn double(site: &str) -> String {
    format!("/cell/{}?site={site}", calc().double)
}
fn all_sum() -> String {
    format!("/cell/{}?scale=1", calc().all_sum)
}

// ---- a transaction held open on a connection of its own -------------------------------------------------------------

/// A transaction on its own connection and thread: `write` runs in it, then it stays open until `release`.
struct Held {
    go: Sender<()>,
    done: std::sync::mpsc::Receiver<()>,
    thread: std::thread::JoinHandle<()>,
}

fn hold(url: String, write: impl FnOnce(&mut Transaction<'_>) + Send + 'static) -> Held {
    let (ready_tx, ready_rx) = channel::<()>();
    let (go_tx, go_rx) = channel::<()>();
    let (done_tx, done_rx) = channel::<()>();
    let thread = std::thread::spawn(move || {
        let cfg: PgConfig = url.parse().unwrap();
        let mut client = cfg.connect(NoTls).unwrap();
        let mut t = client.transaction().unwrap();
        write(&mut t);
        ready_tx.send(()).unwrap();
        go_rx.recv().unwrap();
        t.commit().unwrap();
        done_tx.send(()).unwrap();
    });
    ready_rx.recv().unwrap();
    Held { go: go_tx, done: done_rx, thread }
}

impl Held {
    fn release(self) {
        self.go.send(()).unwrap();
        self.done.recv().unwrap();
        self.thread.join().unwrap();
    }
}

/// The two statements `put_computed_checked` runs in its one transaction, for the computed result `r`.
fn store_computed_result(t: &mut Transaction<'_>, r: &Result3) {
    t.execute(
        "INSERT INTO computed_versions (cell_id, tx, tx_at, asof, asof_at, receipt_hash)
         VALUES ($1, $2, datumesh_instant($2), $3, datumesh_instant($3), $4)
         ON CONFLICT (cell_id, tx, asof) DO NOTHING",
        &[&r.cell_id, &T2, &T2, &r.receipt_hash],
    )
    .unwrap();
    store_check(t, r);
}

/// The `computed_checks` row of `r` (the statement of `put_computed_checked`).
fn store_check(t: &mut Transaction<'_>, r: &Result3) {
    let (fns, names, hosts, licences): (Vec<String>, Vec<String>, Vec<String>, Vec<String>) =
        (vec![r.fn_hash.clone()], vec![], vec![HOST.to_string()], vec!["CC0-1.0".to_string()]);
    let born: i64 = 1;
    t.execute(
        "INSERT INTO computed_checks (cell_id, tx, asof, receipt_hash, fns, names, name_fns, hosts,
            input_licences, born_seq, born_recorded, checked_seq, checked_recorded)
         VALUES ($1, $2, $3, $4, $5, $6, $6, $7, $8, $9, $10, $9, $10)
         ON CONFLICT DO NOTHING",
        &[&r.cell_id, &T2, &T2, &r.receipt_hash, &fns, &names, &hosts, &licences, &born, &T2],
    )
    .unwrap();
}

/// The store's horizon, read on a handle of the rig (0 while a writer is open).
fn horizon(rig: &Rig) -> i64 {
    let store = rig.store.clone();
    common::on_thread(move || {
        let h = store.seq_horizon().unwrap();
        std::mem::forget(store);
        h
    })
}

// ---- B1: a request arrives while another is storing its computed result ----------------------------------------------

/// Request A is storing a computed result; request B arrives while A's transaction is open. After both, every other
/// held answer is still held: no recompute on its next read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b1_pg_a_request_during_a_computed_store_leaves_the_held_answers_held() {
    let Some(rig) = Rig::new().await else { return };
    let n0 = rig.warm().await;
    let a = rig.computed_result("Z1");
    // A: the transaction of a request storing its computed result, open
    let a_tx = hold(rig.p.db_url.clone(), move |t| store_computed_result(t, &a));
    assert_eq!(horizon(&rig), 0, "A's transaction is open: the horizon reads unknown");
    // B: arrives now (a stored cell; a computed one may be told 'pending' while a writer is open, and is asked below)
    let (status, v) = rig.status(&reading("N")).await;
    assert_eq!((status, v.as_deref()), (200, Some("10")), "B's answer");
    assert!(rig.held() >= n0, "B arrived while A stored its result: the memo holds {} answers, held {n0}", rig.held());
    let (status, _) = rig.status(&double("N")).await;
    assert!(status == 200 || status == 202, "a held computed cell during A's store: {status}");
    assert!(rig.held() >= n0, "and after it: the memo holds {} answers, held {n0}", rig.held());
    a_tx.release();
    // after both: every held answer is still held, no recompute on the next read
    for (path, want) in [(double("N"), "20"), (double("S"), "60"), (all_sum(), "40"), (reading("S"), "30")] {
        assert_eq!(rig.settled(&path).await, want, "{path}");
    }
    assert_eq!(rig.held(), n0, "no answer was recomputed (the memo is as warm as before A and B)");
}

/// The same under load: many concurrent reads of computed cells while computed results are stored one after another
/// (each in a transaction held open for a while). The memo never drops below what it held.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b1_pg_stress_concurrent_reads_while_computed_results_are_stored() {
    let Some(rig) = Rig::new().await else { return };
    let n0 = rig.warm().await;
    let results: Vec<Result3> = (0..12).map(|i| rig.computed_result(&format!("Z{i}"))).collect();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let min_seen = Arc::new(AtomicUsize::new(usize::MAX));
    // the sampler of the memo
    let sampler = {
        let (mesh, stop, min_seen) = (rig.mesh.clone(), stop.clone(), min_seen.clone());
        tokio::spawn(async move {
            while !stop.load(Ordering::SeqCst) {
                min_seen.fetch_min(mesh.engine().memo_stats().entries, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
        })
    };
    // the writers: one computed result after another, each held open for 60 ms
    let url = rig.p.db_url.clone();
    let writer = tokio::task::spawn_blocking(move || {
        for r in results {
            let h = hold(url.clone(), move |t| store_computed_result(t, &r));
            std::thread::sleep(std::time::Duration::from_millis(60));
            h.release();
        }
    });
    // the readers
    let mut readers = Vec::new();
    for i in 0..8 {
        let (http, base) = (rig.http.clone(), rig.base.clone());
        readers.push(tokio::spawn(async move {
            let paths = [double("N"), double("S"), all_sum(), reading("N"), reading("S")];
            for round in 0..30 {
                let path = &paths[(i + round) % paths.len()];
                let (status, _) = status_of(&http, &base, path).await;
                assert!(status == 200 || status == 202, "{path}: {status}");
            }
        }));
    }
    for r in readers {
        r.await.unwrap();
    }
    writer.await.unwrap();
    stop.store(true, Ordering::SeqCst);
    sampler.await.unwrap();
    let min = min_seen.load(Ordering::SeqCst);
    assert!(min >= n0, "the memo dropped to {min} answers during the run (it held {n0}): a clear happened");
    for (path, want) in [(double("N"), "20"), (double("S"), "60"), (all_sum(), "40")] {
        assert_eq!(rig.settled(&path).await, want, "{path}");
    }
}

// ---- B2: a writer that writes no version is open ---------------------------------------------------------------------

/// A writer open that writes only a check row (what `put_check_if_absent` writes; the computed version it checks
/// was committed before): a request in between clears nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b2_pg_an_open_check_row_writer_clears_nothing() {
    let Some(rig) = Rig::new().await else { return };
    let n0 = rig.warm().await;
    let r = rig.computed_result("Y1");
    let (url, cell, rh) = (rig.p.db_url.clone(), r.cell_id.clone(), r.receipt_hash.clone());
    // the computed version, committed (`put_computed`), its check not yet
    let store = rig.store.clone();
    common::on_thread(move || {
        store.put_computed(&cell, T2, &rh).unwrap();
        std::mem::forget(store);
    });
    let w = hold(url, move |t| store_check(t, &r));
    assert_eq!(horizon(&rig), 0, "the writer is open: the horizon reads unknown");
    for path in [reading("N"), reading("S"), reading("N")] {
        let (status, v) = rig.status(&path).await;
        assert_eq!(status, 200, "{path}");
        assert!(v.is_some());
        assert!(rig.held() >= n0, "{path} in between: the memo holds {} answers, held {n0}", rig.held());
    }
    w.release();
    for (path, want) in [(double("N"), "20"), (double("S"), "60"), (all_sum(), "40")] {
        assert_eq!(rig.settled(&path).await, want, "{path}");
    }
    assert_eq!(rig.held(), n0, "nothing was recomputed");
}

/// A writer open that has written nothing the follower can see at all, only taken a transaction id (a bare
/// `SELECT txid_current()`): the database still counts it as a writer in flight. A request in between clears nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b2_pg_an_open_transaction_with_an_id_and_no_row_clears_nothing() {
    let Some(rig) = Rig::new().await else { return };
    let n0 = rig.warm().await;
    let w = hold(rig.p.db_url.clone(), |t| {
        t.query_one("SELECT txid_current()", &[]).unwrap();
    });
    assert_eq!(horizon(&rig), 0, "the transaction holds an id: the horizon reads unknown");
    let (status, v) = rig.status(&reading("S")).await;
    assert_eq!((status, v.as_deref()), (200, Some("30")));
    assert!(rig.held() >= n0, "the memo holds {} answers, held {n0}", rig.held());
    w.release();
    for (path, want) in [(double("N"), "20"), (all_sum(), "40")] {
        assert_eq!(rig.settled(&path).await, want, "{path}");
    }
    assert_eq!(rig.held(), n0);
}

// ---- B3: the guard, a feed is still seen while a writer that takes no number is open ----------------------------------

/// Another process (a feed) writes a version while a computed-result writer is also open: the answer after the feed
/// commits is the new value, never the old one held. (May pass today: today every request clears; the fix must keep
/// it, by reading `seq_taken` above what the follower has seen.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b3_pg_a_feed_written_while_a_computed_store_is_open_is_still_seen() {
    let Some(rig) = Rig::new().await else { return };
    let c = calc();
    rig.warm().await;
    let a = rig.computed_result("Z9");
    let a_tx = hold(rig.p.db_url.clone(), move |t| store_computed_result(t, &a));
    assert_eq!(horizon(&rig), 0, "A's transaction is open");
    // a request while A is open, then the feed commits (its own connection; the version trigger's lock is the feed's
    // alone), then the next request
    let (status, v) = rig.status(&reading("N")).await;
    assert_eq!((status, v.as_deref()), (200, Some("10")), "before the feed");
    rig.feed(&[site_cell(&c.reading, "N", "50")]);
    let (status, v) = rig.status(&reading("N")).await;
    assert_eq!(
        (status, v.as_deref()),
        (200, Some("50")),
        "the feed's version is seen with A still open, not the held 10"
    );
    let (status, v) = rig.status(&double("N")).await;
    assert!(status == 202 || (status == 200 && v.as_deref() == Some("100")), "double(N) with A open: {status} {v:?}");
    a_tx.release();
    assert_eq!(rig.settled(&reading("N")).await, "50");
    assert_eq!(rig.settled(&double("N")).await, "100", "the computed answer follows the feed");
    assert_eq!(rig.settled(&all_sum()).await, "80");
    assert_eq!(rig.settled(&reading("S")).await, "30");
}

/// A name no other case of this process shares: the database's name (from the URL) and a process-wide counter.
fn unique_feed_name(url: &str) -> String {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let db = url.rsplit('/').next().unwrap_or("db").split('?').next().unwrap_or("db");
    format!("{db}-{}", COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
}
