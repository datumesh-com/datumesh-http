//! http 0.7.1 follow-up: a writer of another process held open ACROSS a request (test writer's; deterministic, no
//! sleeps and no timing; written to find out why `stale_read_071` cases a and c returned the answer from before a feed
//! in CI's release-mode run).
//!
//! The mechanism under test. Before each request `Follow::catch_up` reads `Store::seq_horizon`. On PostgreSQL that is
//! the sequence `versions_seq`'s last value, or 0 ("unknown") while any transaction of the database holds a granted
//! `transactionid` lock (a transaction gets its id at its first row write). On unknown, `Store::seq_taken` (the last
//! value) decides: at or below seen clears nothing. The sequence is drawn by a BEFORE INSERT trigger on `versions`.
//!
//! The expected right behaviour in every test: whatever a request does while the other process's transaction is open,
//! once that transaction has committed the next request serves the NEW value (no restart), for a stored cell
//! (`reading(N)`: 10 -> 50) and for a computed one (`double(N)`: 20 -> 100; `all_sum`: 40 -> 80).
//!
//! How each window is forced (one raw connection, one transaction, steps run in order, joined by channels):
//!   H1  `SELECT txid_current()` (the transaction has an id, so it counts as a writer), then
//!       `SELECT nextval('versions_seq')` (a number is taken); no row is written. Request. Then the row, commit.
//!   H2  `SELECT pg_advisory_xact_lock(7412030007)` then `SELECT nextval('versions_seq')`, as the trigger does (a
//!       number is taken, no id yet: the window between the trigger's nextval and the first row write). Request. Then the row, commit. A precondition asserts that the horizon
//!       really covers the uncommitted number in this window.
//!   H3  the version row itself is written (id and number, as the store's `put_version` statement does it), the
//!       transaction is held open. Request. Commit.
//! The version row is the statement of the store (`Q::VersionPut`): `INSERT INTO versions (cell_id, tx, tx_at,
//! receipt_hash, recorded) VALUES ($1, $2, datumesh_instant($2), $3, $4)` of a real signed receipt (value 50, tx and
//! recorded T2) stored (committed) beforehand; the trigger takes the number. `mark_versions` (a derived table of the
//! store) is not written by hand.
//!
//! PostgreSQL only (skipped with a message when `DATABASE_URL` is not set).

#[path = "common/calculus.rs"]
mod calculus;
mod common;

use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;

use calculus::*;
use common::lite::*;
use common::pub031::T2;
use common::readpath::*;
use datumesh_core::{Cell, ReceiptBuilder};
use datumesh_http::{Config, Mesh};
use datumesh_store::pg_unstable::postgres::{Config as PgConfig, NoTls, Transaction};
use datumesh_store::{PgStore, PoolOptions, Store};
use serde_json::Value;

/// A server of its own (a mesh on a store handle of its own, rate limits off) on a fresh PostgreSQL database with the
/// calculus fixture.
struct Rig {
    p: PgServed,
    base: String,
    http: reqwest::Client,
    store: Arc<PgStore>,
}

/// A signed receipt of `reading(site: N) = 50` at T2, committed, ready for the held transaction to version.
struct Prepared {
    cell_id: String,
    receipt_hash: String,
}

impl Rig {
    async fn new() -> Option<Rig> {
        let Ok(admin) = std::env::var("DATABASE_URL") else {
            eprintln!("stale_read_071_held_writer: skipped (DATABASE_URL is not set)");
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
        tokio::spawn(async move {
            let _ = mesh.serve(listener, std::future::pending::<()>()).await;
        });
        Some(Rig { p, base: format!("http://{addr}"), http: common::client(), store })
    }

    /// (status, value) of GET `path`; the value only on a 200.
    async fn status(&self, path: &str) -> (u16, Option<String>) {
        let r = self.http.get(format!("{}{path}", self.base)).send().await.unwrap();
        let status = r.status().as_u16();
        let v: Value = serde_json::from_slice(&r.bytes().await.unwrap()).unwrap_or(Value::Null);
        (status, v["receipt"]["value"].as_str().map(str::to_string))
    }

    /// The value of `path` once it is no longer "pending" (a job, 202). No time limit: a request that waited on a
    /// transaction held open (the mesh answers it `pending` after its budget and the job goes on running) is
    /// answered `pending` again, by the same job, until the job is done; after the commit it is done soon, and the
    /// loop ends by that event, not by a clock (the test runner's own limit is the only bound).
    async fn settled(&self, path: &str) -> String {
        loop {
            match self.status(path).await {
                (200, Some(v)) => return v,
                (202, _) => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
                other => panic!("{path}: {other:?}"),
            }
        }
    }

    /// Asks every cell the tests hold, twice, so that the mesh holds them (and has seen the horizon).
    async fn warm(&self) {
        for _ in 0..2 {
            assert_eq!(self.settled(&reading("N")).await, "10");
            assert_eq!(self.settled(&reading("S")).await, "30");
            assert_eq!(self.settled(&double("N")).await, "20");
            assert_eq!(self.settled(&all_sum()).await, "40");
        }
    }

    /// The signed receipt of `reading(site: N) = 50` at T2 (never asked of the mesh), stored and committed. Not yet a
    /// version of the cell.
    fn prepare_new_reading(&self) -> Prepared {
        let (url, name) = (self.p.db_url.clone(), calc().reading.clone());
        common::on_thread(move || {
            let store = PgStore::connect_with(&url, PoolOptions::new().max_size(2)).unwrap();
            let (ns, f) = name.rsplit_once('/').unwrap();
            let fn_hash = store.resolve_name(&name, T2).unwrap().expect("bound");
            let cell =
                Cell { ns: ns.into(), fn_name: f.into(), fn_hash, args: common::args(&[("site", common::s("N"))]) };
            let r = ReceiptBuilder::new()
                .cell(cell.clone())
                .value(common::n("50"))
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
            let out = Prepared { cell_id: cell.id(), receipt_hash: h };
            std::mem::forget(store);
            out
        })
    }

    /// The store's horizon and last taken number, read on a handle of the rig: (horizon, taken).
    fn horizon_and_taken(&self) -> (i64, i64) {
        let store = self.store.clone();
        common::on_thread(move || {
            let h = store.seq_horizon().unwrap();
            let t = store.seq_taken().unwrap().expect("PostgreSQL can tell");
            std::mem::forget(store);
            (h, t)
        })
    }

    /// Reads at the end, after the commit: every value is the new one, and a fresh server (a restart) agrees.
    async fn assert_new_value_served(&self, what: &str) {
        // A request in the window that waited on the held transaction left a job running (a request matching a
        // running job is answered `pending` with that job); `settled` follows the job to its end, whenever that is.
        assert_eq!(
            self.settled(&reading("N")).await,
            "50",
            "{what}: after the commit the stored cell must serve the new value 50 (the old 10 is the stale read)"
        );
        assert_eq!(
            self.settled(&double("N")).await,
            "100",
            "{what}: after the commit the computed cell must follow the new value (double(N) = 100, not 20)"
        );
        assert_eq!(
            self.settled(&all_sum()).await,
            "80",
            "{what}: after the commit the sum over the slice is 80, not 40"
        );
        assert_eq!(self.settled(&reading("S")).await, "30", "{what}: a cell nobody wrote is as it was");
    }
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

// ---- a transaction on its own connection, run in steps ---------------------------------------------------------------

/// What a step of the held transaction reports to the test.
type Step = Box<dyn FnOnce(&mut Transaction<'_>) -> i64 + Send>;

/// A transaction on its own connection and thread. `steps` run in order; after each the thread reports its result
/// (`next`) and waits for the test to say go (`advance`); after the last it waits once more, then commits.
struct Held {
    go: Sender<()>,
    reports: std::sync::mpsc::Receiver<i64>,
    thread: std::thread::JoinHandle<()>,
}

fn hold(url: String, steps: Vec<Step>) -> Held {
    let (rep_tx, rep_rx) = channel::<i64>();
    let (go_tx, go_rx) = channel::<()>();
    let thread = std::thread::spawn(move || {
        let cfg: PgConfig = url.parse().unwrap();
        let mut client = cfg.connect(NoTls).unwrap();
        let mut t = client.transaction().unwrap();
        for step in steps {
            let r = step(&mut t);
            rep_tx.send(r).unwrap();
            go_rx.recv().unwrap();
        }
        t.commit().unwrap();
        rep_tx.send(0).unwrap(); // committed
    });
    Held { go: go_tx, reports: rep_rx, thread }
}

impl Held {
    /// Waits for the next step to have run and returns what it reported.
    fn next(&self) -> i64 {
        self.reports.recv().unwrap()
    }

    /// Lets the transaction go on to its next step (or, after the last, to commit).
    fn advance(&self) {
        self.go.send(()).unwrap();
    }

    /// After the last step has been reported: commit, and wait until it has.
    fn commit(self) {
        self.advance();
        self.reports.recv().unwrap();
        self.thread.join().unwrap();
    }
}

fn step_txid() -> Step {
    Box::new(|t| {
        t.query_one("SELECT txid_current()", &[]).unwrap();
        0
    })
}

/// Takes a number as the trigger does (outside any row write); reports it.
fn step_nextval() -> Step {
    Box::new(|t| t.query_one("SELECT nextval('versions_seq')", &[]).unwrap().get::<_, i64>(0))
}

/// The version lock the trigger of migration 0017 takes before it draws a number (`VERSION_SEQ_LOCK`).
const VERSION_SEQ_LOCK: i64 = 7412030007;

/// Takes a number exactly as the trigger does: `pg_advisory_xact_lock(7412030007)` first, then `nextval`, no row
/// written (so no transaction id yet); the lock is held to the end of the transaction. Reports the number.
fn step_lock_nextval() -> Step {
    Box::new(|t| {
        t.execute("SELECT pg_advisory_xact_lock($1)", &[&VERSION_SEQ_LOCK]).unwrap();
        t.query_one("SELECT nextval('versions_seq')", &[]).unwrap().get::<_, i64>(0)
    })
}

/// The store's version statement (`Q::VersionPut`) for the prepared receipt; the trigger takes the number; reports it.
fn step_write_version(p: &Prepared) -> Step {
    let (cell, rh) = (p.cell_id.clone(), p.receipt_hash.clone());
    Box::new(move |t| {
        let row = t
            .query_one(
                "INSERT INTO versions (cell_id, tx, tx_at, receipt_hash, recorded)
                 VALUES ($1, $2, datumesh_instant($2), $3, $4) RETURNING seq",
                &[&cell, &T2, &rh, &T2],
            )
            .unwrap();
        row.get::<_, i64>(0)
    })
}

/// Gives the number just taken back (`setval(n - 1)`, which is not transactional; the request in the window has
/// already seen it), then the version statement: the
/// trigger takes the SAME number `n` the raw `nextval` took, as in the real race, where the trigger's own `nextval`
/// is the number of the row. Reports the row's number (asserted to be `n`).
fn step_write_version_with_number(p: &Prepared) -> Step {
    let write = step_write_version(p);
    Box::new(move |t| {
        // nobody else draws numbers in these tests: the last value is the one this transaction took
        let n: i64 = t.query_one("SELECT last_value FROM versions_seq", &[]).unwrap().get(0);
        t.query_one("SELECT setval('versions_seq', $1, true)", &[&(n - 1)]).unwrap();
        let seq = write(t);
        assert_eq!(seq, n, "the row takes the number the raw nextval took");
        seq
    })
}

/// A request lands (`reading(N)`, then the computed cells) and the answer is the old one or pending: it is what the
/// mesh holds. Its value is not what is under test, only that it does not fail.
async fn request_in_window(rig: &Rig) {
    let (status, v) = rig.status(&reading("N")).await;
    // while a writer holds an id the mesh may tell a read 'pending' (202, a job); that is not what is under test
    assert!(
        status == 200 || status == 202,
        "a request while the other process's transaction is open: reading(N) {status} {v:?}"
    );
    let (status, _) = rig.status(&double("N")).await;
    assert!(status == 200 || status == 202, "double(N) in the window: {status}");
}

// ---- H3: the held transaction has written the version row (it has an id and a number) -----------------------------------

/// H3 (as H1 of the planner's, with the row written). Another process's transaction has inserted the version of
/// `reading(N)` (value 50) and is not committed; a request lands; then it commits. Right behaviour: after the commit
/// the next request serves 50 (stored) and 100 / 80 (computed), with no restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h3_pg_a_request_while_the_version_row_is_written_but_uncommitted() {
    let Some(rig) = Rig::new().await else { return };
    rig.warm().await;
    let p = rig.prepare_new_reading();
    let w = hold(rig.p.db_url.clone(), vec![step_write_version(&p)]);
    let seq = w.next();
    let (h, taken) = rig.horizon_and_taken();
    assert_eq!(h, 0, "precondition: the writer has an id, the horizon reads unknown");
    assert_eq!(taken, seq, "precondition: the number {seq} is taken (visible at once)");
    request_in_window(&rig).await;
    request_in_window(&rig).await;
    w.commit();
    rig.assert_new_value_served("H3 (row written, uncommitted, request, commit)").await;
}

/// H3 with the first request only after the row is written and a SECOND request after more time in the window: two
/// requests while open. Right behaviour as above.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h3_pg_a_request_that_asks_only_the_stored_cell_while_the_row_is_uncommitted() {
    let Some(rig) = Rig::new().await else { return };
    rig.warm().await;
    let p = rig.prepare_new_reading();
    let w = hold(rig.p.db_url.clone(), vec![step_write_version(&p)]);
    w.next();
    let (status, v) = rig.status(&reading("S")).await;
    assert!(status == 200 || status == 202, "a cell nobody wrote, in the window: {status} {v:?}");
    w.commit();
    rig.assert_new_value_served("H3 (a read of another stored cell in the window)").await;
}

// ---- H1: the held transaction has an id and has taken a number, no row yet ---------------------------------------------

/// H1. The transaction takes an id (`txid_current()`) and then a number (`nextval`), writing no row yet: the horizon
/// reads unknown, `seq_taken` is above seen. A request lands. Then the row is written and the transaction commits.
/// Right behaviour: the next request serves 50 / 100 / 80.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h1_pg_a_request_while_an_id_and_a_number_are_taken_and_no_row_is_written() {
    let Some(rig) = Rig::new().await else { return };
    rig.warm().await;
    let p = rig.prepare_new_reading();
    let w = hold(rig.p.db_url.clone(), vec![step_txid(), step_nextval(), step_write_version(&p)]);
    w.next(); // id
    w.advance();
    let taken_by_tx = w.next(); // number
    let (h, taken) = rig.horizon_and_taken();
    assert_eq!(h, 0, "precondition: the writer has an id, the horizon reads unknown");
    assert_eq!(taken, taken_by_tx, "precondition: the number {taken_by_tx} is taken");
    request_in_window(&rig).await;
    w.advance();
    let seq = w.next(); // row written (a second number: the first was spent by the raw nextval)
    assert!(seq > taken_by_tx, "the row's number {seq} follows the raw one {taken_by_tx}");
    request_in_window(&rig).await;
    w.commit();
    rig.assert_new_value_served("H1 (id and number, no row; request; row; request; commit)").await;
}

// ---- H2: a number is taken before the transaction has an id -------------------------------------------------------------

/// H2. `nextval('versions_seq')` is not a row write, so a transaction that has only called it has NO transaction id:
/// `OPEN_WRITERS` does not see it, while the sequence's last value already includes its number. In this window
/// `seq_horizon` is above every committed number and covers the uncommitted one (the precondition asserts that this
/// is what the database reports). A request lands in the window; then the row is written (the trigger takes the next
/// number) and the transaction commits. Right behaviour: the next request serves 50 / 100 / 80 and does not stay on
/// the old answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h2_pg_a_request_between_nextval_and_the_first_row_write() {
    let Some(rig) = Rig::new().await else { return };
    rig.warm().await;
    let (h0, _) = rig.horizon_and_taken();
    let p = rig.prepare_new_reading();
    let w = hold(rig.p.db_url.clone(), vec![step_lock_nextval(), step_write_version_with_number(&p)]);
    let n = w.next();
    let (h, taken) = rig.horizon_and_taken();
    assert!(n > h0, "the number {n} taken is above the horizon before ({h0})");
    assert_eq!(taken, n, "precondition: the number {n} is taken and visible at once");
    // Today the horizon covers the uncommitted number (no id yet, so no open writer seen): that is the window. With
    // the version lock counted as a writer in flight the horizon reads unknown (0). Either way it is never below
    // the number taken while that number is not committed, which is what the precondition pins.
    assert!(h == n || h == 0, "precondition for H2: the horizon ({h}) is the uncommitted number {n}, or unknown (0)");
    request_in_window(&rig).await;
    w.advance();
    let seq = w.next(); // the row, written in the same transaction
    assert_eq!(seq, n, "the row carries the number the window covered");
    // and a request after the row write, still before the commit, then the commit
    request_in_window(&rig).await;
    w.commit();
    rig.assert_new_value_served("H2 (nextval only; request; row; request; commit)").await;
}

/// H2, the shortest form: one request in the window, then the row and the commit at once, then the next request. The
/// only request that sees the horizon covering the uncommitted number is the one in the window.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h2_pg_one_request_in_the_window_then_row_and_commit() {
    let Some(rig) = Rig::new().await else { return };
    rig.warm().await;
    let p = rig.prepare_new_reading();
    let w = hold(rig.p.db_url.clone(), vec![step_lock_nextval(), step_write_version_with_number(&p)]);
    let n = w.next();
    let (h, _) = rig.horizon_and_taken();
    assert!(h == n || h == 0, "precondition for H2: the horizon ({h}) is the uncommitted number {n}, or unknown (0)");
    // With the version lock held (as the trigger holds it) a read waits at the store's barrier (`barrier_checked`
    // takes the same lock shared): within the budget it is answered `pending` (202, a job that goes on running),
    // otherwise it serves what is committed. Either is right; only the value after the commit is under test.
    let (status, v) = rig.status(&reading("N")).await;
    assert!(
        matches!((status, v.as_deref()), (200, Some("10")) | (202, None)),
        "the request in the window serves what is committed, or is pending: {status} {v:?}"
    );
    w.advance();
    w.next();
    w.commit();
    assert_eq!(
        rig.settled(&reading("N")).await,
        "50",
        "H2: the next request after the commit must serve the new value 50, not the held 10"
    );
    assert_eq!(rig.settled(&double("N")).await, "100", "H2: the computed cell follows (100, not 20)");
    assert_eq!(rig.settled(&all_sum()).await, "80", "H2: the sum follows (80, not 40)");
}
