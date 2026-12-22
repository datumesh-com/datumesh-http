//! http 0.7.1, the stale read (a feed process writing beside a long-lived server). Written before the fix.
//!
//! A long-lived mesh server (`datumesh-mesh serve`) is told only of its own writes (`Mesh::stored_version_added`: the
//! engine memo and the mesh's latest cache). In production the feeds run as separate short-lived processes
//! (`datumesh-mesh publish-stored`) on the same database. So after a feed wrote, the server kept answering
//!   (1) the old value of a stored cell it had answered, and
//!   (2) a computed answer (a sum over a slice) from before the new member or version.
//! A cell never asked before was read right.
//!
//! The server here is a real `Mesh` served on loopback and read over HTTP; the feed is a SECOND store handle on the same
//! database (a second `SqliteStore::open` of the file; a second `PgStore` on the same PostgreSQL database) publishing
//! `publish-stored` lines, sharing nothing in memory with the server. Each scenario runs on SQLite and on PostgreSQL
//! (the latter needs `DATABASE_URL`; skipped with a message when it is not set).
//!
//! The fix these tests pin: before a request reaches the engine or the caches the mesh asks the store's order-number
//! horizon (`Store::seq_horizon`) and clears the memo and the latest cache if another process wrote.
//!
//! Fixture: the calculus one (`reading(site)`: N = 10, S = 30; `double(site) = reading * 2`; `all_sum(scale) =
//! sum(reading(site: *)) * scale`), published at NOW; the feed publishes at T2.

#[path = "common/calculus.rs"]
mod calculus;
mod common;

use std::sync::Arc;

use calculus::*;
use common::lite::*;
use common::pub031::{opts, write, T2};
use common::readpath::*;
use datumesh_core::{Cell, ReceiptBuilder};
use datumesh_http::publish::publish_stored_with;
use datumesh_http::{Config, Mesh};
use datumesh_store::pg_unstable::postgres::{Config as PgConfig, NoTls};
use datumesh_store::{PgStore, PoolOptions, SqliteStore, Store};
use serde_json::Value;

/// A later feed time than T2 (the same value as `catworld::T3`).
const T3: &str = "2026-11-15T12:00:03.000000Z";

/// A server on `store` (a handle of its own), on loopback.
async fn serve_on(store: Arc<dyn Store + Send + Sync>) -> (String, tokio::task::JoinHandle<()>) {
    let mesh = common::bl(|| {
        Mesh::builder(Config::new(HOST), store)
            .signing_key(common::key_for(HOST))
            .clock(Arc::new(FixedClock(MESH_NOW)))
            .build()
            .unwrap()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = mesh.serve(listener, std::future::pending::<()>()).await;
    });
    (format!("http://{addr}"), task)
}

/// The two kinds of database a scenario runs on.
enum Env {
    Lite(Served),
    Pg(PgServed),
}

impl Env {
    /// The long-lived server, its first requests, and the feed's handle on the same database.
    async fn lite(label: &str) -> Env {
        let lines = whatif_lines(&calc());
        Env::Lite(serve_lite(label, &lines, None, |_| {}).await)
    }

    async fn pg() -> Option<Env> {
        let Ok(admin) = std::env::var("DATABASE_URL") else {
            eprintln!("stale_read_071: PostgreSQL case skipped (DATABASE_URL is not set)");
            return None;
        };
        Some(Env::Pg(serve_pg(&admin, &whatif_lines(&calc()), None).await))
    }

    /// GET `path` on the long-lived server.
    async fn get(&self, path: &str) -> Value {
        match self {
            Env::Lite(s) => s.get(path).await,
            Env::Pg(p) => p.get(path).await,
        }
    }

    /// The value (text) of the receipt of `path` on the long-lived server.
    async fn value(&self, path: &str) -> String {
        let v = self.get(path).await;
        v["receipt"]["value"].as_str().unwrap_or_else(|| panic!("a value in {v}")).to_string()
    }

    /// What the feed process does: opens the database on a handle of its own, publishes `lines` at T2, closes.
    fn feed(&self, lines: &[String]) {
        self.feed_at(lines, T2);
    }

    /// The same, publishing at the time `at`. A second feed to the same cell needs a later time than the first: a
    /// version at the same tx is refused by `publish_stored_with`.
    fn feed_at(&self, lines: &[String], at: &'static str) {
        match self {
            Env::Lite(s) => {
                let f = write(&s.lite, "feed.jsonl", lines);
                let store = SqliteStore::open(s.lite.path("store.db")).unwrap();
                publish_stored_with(&store, &s.lite.key, HOST, &[HOST.to_string()], &f, &opts(at))
                    .unwrap_or_else(|e| panic!("feed refused: {e}"));
            }
            Env::Pg(p) => {
                let (url, lines) = (p.db_url.clone(), lines.to_vec());
                common::on_thread(move || {
                    let uniq = unique_feed_name(&url);
                    let dir = out_path(&format!("stale-feed-{}-{uniq}", std::process::id()));
                    std::fs::create_dir_all(&dir).unwrap();
                    let f = dir.join(format!("feed-{uniq}.jsonl"));
                    std::fs::write(&f, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
                    let store = PgStore::connect_with(&url, PoolOptions::new().max_size(2)).unwrap();
                    let key = common::key_for(HOST);
                    publish_stored_with(&store, &key, HOST, &[HOST.to_string()], &f, &opts(at))
                        .unwrap_or_else(|e| panic!("feed refused: {e}"));
                    let _ = std::fs::remove_dir_all(&dir);
                });
            }
        }
    }

    /// A fresh server (a new mesh on a new handle of the same database): what a restart, or another replica, answers.
    async fn fresh(&self) -> (String, tokio::task::JoinHandle<()>) {
        match self {
            Env::Lite(s) => {
                let store = SqliteStore::open(s.lite.path("store.db")).unwrap();
                serve_on(Arc::new(store)).await
            }
            Env::Pg(p) => {
                let url = p.db_url.clone();
                let store =
                    common::on_thread(move || PgStore::connect_with(&url, PoolOptions::new().max_size(4)).unwrap());
                let store = Arc::new(store);
                // Never dropped on a runtime thread (see `PgServed`).
                std::mem::forget(store.clone());
                serve_on(store).await
            }
        }
    }
}

async fn fresh_value(base: &str, path: &str) -> String {
    let r = reqwest::get(format!("{base}{path}")).await.unwrap();
    let status = r.status().as_u16();
    let body = r.bytes().await.unwrap();
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(status, 200, "{path}: {v}");
    v["receipt"]["value"].as_str().unwrap_or_else(|| panic!("a value in {v}")).to_string()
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

// ---- (a) a new version of a stored cell the server already answered -------------------------------------------------

async fn a_stored_cell(env: Env) {
    let c = calc();
    assert_eq!(env.value(&reading("N")).await, "10");
    assert_eq!(env.value(&reading("N")).await, "10", "twice: the latest cache holds it");
    env.feed(&[site_cell(&c.reading, "N", "50")]);
    assert_eq!(env.value(&reading("N")).await, "50", "the server's next answer is the feed's new version");
    assert_eq!(env.value(&reading("S")).await, "30", "a cell the feed did not touch is as it was");
    // a request naming an asof after the feed's version
    let r = env.value(&format!("{}&asof=2026-11-15T13:00:00.000000Z", reading("N"))).await;
    assert_eq!(r, "50", "with an asof after the feed's version");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lite_a_stored_cell_follows_another_process() {
    a_stored_cell(Env::lite("stale-a").await).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pg_a_stored_cell_follows_another_process() {
    if let Some(env) = Env::pg().await {
        a_stored_cell(env).await;
    }
}

// ---- (b) a new member of a slice under a computed function the server already answered ------------------------------

async fn b_new_member(env: Env) {
    let c = calc();
    assert_eq!(env.value(&all_sum()).await, "40");
    assert_eq!(env.value(&double("N")).await, "20");
    env.feed(&[site_cell(&c.reading, "W", "5")]);
    assert_eq!(env.value(&all_sum()).await, "45", "the sum over the slice includes the feed's new member");
    // the slice itself, and a computed answer over an old member, are unchanged and right
    let slice = env.get(&format!("/slice/{}?site=*", c.reading)).await;
    assert_eq!(slice["members"].as_array().map(Vec::len), Some(3), "{slice}");
    assert_eq!(env.value(&double("N")).await, "20");
    // and a second new member, after the first answer
    env.feed(&[site_cell(&c.reading, "E", "100")]);
    assert_eq!(env.value(&all_sum()).await, "145", "a second feed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b_lite_a_new_slice_member_is_in_the_next_sum() {
    b_new_member(Env::lite("stale-b").await).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b_pg_a_new_slice_member_is_in_the_next_sum() {
    if let Some(env) = Env::pg().await {
        b_new_member(env).await;
    }
}

// ---- (c) a computed result over an input the other process replaced is not stored as fresh -------------------------

async fn c_not_stored_stale(env: Env) {
    let c = calc();
    assert_eq!(env.value(&reading("N")).await, "10", "the server has read the input");
    env.feed(&[site_cell(&c.reading, "N", "50")]);
    // first read of double(N) after the feed: right, and what it stores is right
    assert_eq!(env.value(&double("N")).await, "100", "first read after the feed");
    let (base, task) = env.fresh().await;
    assert_eq!(fresh_value(&base, &double("N")).await, "100", "a fresh server: what the first one stored");
    assert_eq!(fresh_value(&base, &double("N")).await, "100", "a fresh server, second read");
    assert_eq!(env.value(&double("N")).await, "100", "the first server, again");
    task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn c_lite_a_computed_result_over_a_replaced_input_is_not_stored_stale() {
    c_not_stored_stale(Env::lite("stale-c").await).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn c_pg_a_computed_result_over_a_replaced_input_is_not_stored_stale() {
    if let Some(env) = Env::pg().await {
        c_not_stored_stale(env).await;
    }
}

// ---- (d) a request with no feed in between ------------------------------------------------------------------------

/// With nobody else writing, answers do not change between requests (a guard against a fix that breaks the memo).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn d_lite_no_other_writer_answers_are_steady_and_a_later_feed_is_still_seen() {
    let env = Env::lite("stale-d").await;
    let c = calc();
    for _ in 0..3 {
        assert_eq!(env.value(&all_sum()).await, "40");
    }
    env.feed(&[site_cell(&c.reading, "S", "31")]);
    for _ in 0..3 {
        assert_eq!(env.value(&all_sum()).await, "41");
    }
    env.feed_at(&[site_cell(&c.reading, "S", "32")], T3);
    assert_eq!(env.value(&all_sum()).await, "42", "a second feed after the first was seen");
}

// ---- (e) PostgreSQL: a writer in flight -------------------------------------------------------------------------

/// A writer holds a version row, uncommitted (its order number taken, its transaction open: the store's horizon reads
/// 0 meanwhile), and the server answers during that time. When the writer commits, the server's next answer includes
/// the version: a server that took the sequence's last value as "seen" while the writer was open would skip it.
///
/// Two committed writers cannot be made to commit out of order here: the store's version trigger takes an advisory lock
/// at the insert and holds it to commit, so a second writer waits for the first. This is the case that remains (a
/// number taken, not committed, while others read), the one the store's horizon exists for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e_pg_a_version_committed_after_the_server_read_during_the_write_is_not_skipped() {
    let Some(env) = Env::pg().await else { return };
    let Env::Pg(p) = &env else { unreachable!() };
    let c = calc();
    assert_eq!(env.value(&reading("N")).await, "10");
    assert_eq!(env.value(&double("N")).await, "20");
    // the receipt of reading(N) = 50 at T2, put (committed) without its version
    let url = p.db_url.clone();
    let (cell_id, receipt_hash) = common::on_thread({
        let url = url.clone();
        let name = c.reading.clone();
        move || {
            let store = PgStore::connect_with(&url, PoolOptions::new().max_size(2)).unwrap();
            let (ns, f) = name.rsplit_once('/').unwrap();
            let fn_hash = store.resolve_name(&name, T2).unwrap().expect("bound");
            let a = common::args(&[("site", common::s("N"))]);
            let cell = Cell { ns: ns.into(), fn_name: f.into(), fn_hash: fn_hash.clone(), args: a };
            let key = common::key_for(HOST);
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
                .sign(&key)
                .unwrap();
            let h = store.put_receipt(&common::receipt_json(&r)).unwrap();
            let out = (cell.id(), h);
            std::mem::forget(store);
            out
        }
    });
    // the writer: its own connection and transaction, in a thread
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let writer = std::thread::spawn(move || {
        let cfg: PgConfig = url.parse().unwrap();
        let mut client = cfg.connect(NoTls).unwrap();
        let mut t = client.transaction().unwrap();
        t.execute(
            "INSERT INTO versions (cell_id, tx, tx_at, receipt_hash, recorded) \
             VALUES ($1, $2, datumesh_instant($2), $3, $2)",
            &[&cell_id, &T2, &receipt_hash],
        )
        .unwrap();
        ready_tx.send(()).unwrap();
        go_rx.recv().unwrap();
        t.commit().unwrap();
        done_tx.send(()).unwrap();
    });
    ready_rx.recv().unwrap();
    // while the writer is open: the server answers with what is committed, or says "pending" (a computed answer waits
    // for writers in flight); either way it must not remember the writer's order number as seen
    for path in [reading("N"), double("N"), all_sum()] {
        let r = p.http.get(format!("{}{path}", p.served_base)).send().await.unwrap();
        let status = r.status().as_u16();
        let body = r.text().await.unwrap();
        assert!(status == 200 || status == 202, "{path} during the write: {status} {body}");
        if status == 200 {
            assert!(!body.contains("\"value\":\"50\"") && !body.contains("\"value\":\"100\""), "{path}: {body}");
        }
    }
    go_tx.send(()).unwrap();
    done_rx.recv().unwrap();
    writer.join().unwrap();
    assert_eq!(settled(p, &reading("N")).await, "50", "the version committed after the server's read is seen");
    assert_eq!(settled(p, &double("N")).await, "100", "and the computed answer follows it");
    assert_eq!(settled(p, &all_sum()).await, "80");
}

/// The value of `path` once the answer is no longer "pending" (a job, 202), for up to 10 s.
async fn settled(p: &PgServed, path: &str) -> String {
    for _ in 0..40 {
        let r = p.http.get(format!("{}{path}", p.served_base)).send().await.unwrap();
        let status = r.status().as_u16();
        let v: Value = serde_json::from_slice(&r.bytes().await.unwrap()).unwrap();
        if status == 200 {
            return v["receipt"]["value"].as_str().unwrap_or_else(|| panic!("a value in {v}")).to_string();
        }
        assert_eq!(status, 202, "{path}: {v}");
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    panic!("{path} stayed pending");
}

/// A name no other case of this process shares: the database's name (from the URL) and a process-wide counter.
fn unique_feed_name(url: &str) -> String {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let db = url.rsplit('/').next().unwrap_or("db").split('?').next().unwrap_or("db");
    format!("{db}-{}", COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
}
