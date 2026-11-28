//! http 0.6.1, CONTRACT-patch-0.6.1 item 6 (6b): no periodic job does work that grows with the data when nothing
//! changed. Each first reads a marker whose cost does not grow with the data, and works only when it moved. Written
//! first; the idle tests FAIL until then.
//!
//! On PostgreSQL (`DATABASE_URL`) with the read probe of `common/h0410.rs`: the rows of `catalog_entries` (Catalog),
//! of the cell tables (Cells) and of `key_values` (KeyValues) the mesh visits. Each test frees the job under test and
//! holds the others back an hour (`DATUMESH_*_FIRST_BUILD_DELAY_SECS`), with the job's interval short (1 s) where a
//! knob exists, and measures a window in which the job ticks several times and nothing is written. The fixture is
//! large enough that one full read is far above the bound: 150 catalogue entries with facets, a cell each, and the
//! catalogue job's cells over them.
//!
//! The index thread (`find::reindex`: the generic words, the value counts) runs at start and then every 30 s, with no
//! knob, so its tests take about 80 s; the find answers (`FIND_REFRESH`, 300 s, no knob) take about 320 s. A window of
//! a short test ends before the index thread's second tick.
//!
//! Each "after a change" test writes straight to the store, as a publish from another process does (the
//! `datumesh-mesh publish-stored` command, a bundle import on another mesh process): a marker kept in the mesh process
//! alone would not see it.
//!
//! The bound [`IDLE`] allows a marker read that visits a row or two of these tables on each tick (an index probe); a
//! full read of the fixture visits 150 and more.

mod common;
#[path = "common/h0410.rs"]
mod h0410;

use std::time::{Duration, Instant};

use common::lite::*;
use common::pub031::{function_line, T1, T2};
use h0410::*;
use serde_json::{json, Value};

const T3: &str = "2026-11-15T12:00:03.000000Z";
const T4: &str = "2026-11-15T12:00:04.000000Z";
/// The licence of the catalogue job's cells.
const LICENCE: &str = "CC-BY-4.0";
/// The entries of the fixture's catalogue.
const ENTRIES: usize = 150;
/// The most rows of a group an idle window may visit (a marker probe on each tick).
const IDLE: u64 = 10;

fn date_sig() -> String {
    r#"{"args":{"date":{"type":"date","valid":true}},"order":["date"],"returns":{"type":"number","unit":"1"}}"#
        .to_string()
}

fn relay_name(domain: &str, f: &str) -> String {
    format!("{HOST}/relay/{domain}/{f}")
}

fn source(domain: &str) -> Value {
    json!({"name": domain, "url": format!("https://{domain}/data.csv"), "retrieved": "2026-11-15T10:00:00.000000Z",
        "takeover": format!("https://{HOST}/takeover/{domain}")})
}

/// A relayed cell of `name` (its `source` names the domain after `/relay/`) on `day`, value `v`.
fn relay_cell(name: &str, day: &str, v: &str) -> String {
    let domain = name.split("/relay/").nth(1).unwrap().split('/').next().unwrap();
    json!({"cell": {"fn": name, "args": {"date": {"type": "date", "value": day}}}, "licence": "CC0-1.0",
        "summary": "Synthetic test data.", "value": {"type": "number", "value": v}, "source": source(domain)})
    .to_string()
}

/// A catalogue entry with facets (a subject of the catalogue job).
fn entry_line(name: &str, i: usize) -> String {
    json!({"catalog": name, "kind": "function", "label": format!("Rate number {i}"),
        "description": format!("A synthetic rate, number {i}."), "examples": [], "dictionary": {},
        "facets": {"domain": [format!("dom{}", i % 5)], "thing": [format!("thing{i:03}")], "measure": ["rate"],
            "region": ["world"], "frequency": ["daily"]}})
    .to_string()
}

/// The lines of one relayed function with facets: its function, one cell, its entry.
fn function_lines(name: &str, i: usize) -> Vec<String> {
    vec![function_line(name, &date_sig(), None), relay_cell(name, "2026-03-02", "1.5"), entry_line(name, i)]
}

/// The catalogue fixture: [`ENTRIES`] relayed functions with facets, then the catalogue job's run over them.
fn catalogue(label: &str) -> Fx {
    let fx = Fx::pg(label);
    let mut fns = Vec::new();
    let mut rest = Vec::new();
    for i in 0..ENTRIES {
        let mut l = function_lines(&relay_name(&format!("src{}.org", i % 5), &format!("f{i:03}")), i);
        fns.push(l.remove(0));
        rest.append(&mut l);
    }
    fx.publish(&fns, T1);
    fx.publish(&rest, T2);
    catalogue_job(&fx, T3);
    fx
}

/// The catalogue job (`datumesh-mesh catalog-build`) at `clock`.
fn catalogue_job(fx: &Fx, clock: &'static str) {
    let (store, key) = (fx.store.clone(), fx.key.clone());
    common::on_thread(move || {
        datumesh_http::catalog_build::catalog_build_with(&*store, &key, HOST, LICENCE, &common::pub031::opts(clock))
            .unwrap_or_else(|e| panic!("the catalogue job: {e}"))
    });
}

/// A new relayed function with facets, from a new domain, written straight to the store.
fn publish_new(fx: &Fx, domain: &str) -> String {
    let name = relay_name(domain, "fresh");
    let mut l = function_lines(&name, 999);
    let f = l.remove(0);
    fx.publish(&[f], T3);
    fx.publish(&l, T4);
    name
}

/// The variables: every background build held an hour but `free`, the catalogue's too unless it is freed, and `extra`.
fn vars<'a>(free: &[&str], extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut v = held(free);
    if !free.contains(&"catalog") {
        v.push(("DATUMESH_CATALOG_FIRST_BUILD_DELAY_SECS", "3600"));
    }
    v.extend_from_slice(extra);
    v
}

fn reads(w: &W, groups: &[Group]) -> Vec<u64> {
    groups.iter().map(|g| w.fx.probe().reads(*g)).collect()
}

/// The rows of each group visited over `secs` seconds from now.
async fn window(w: &W, groups: &[Group], secs: u64) -> Vec<u64> {
    let r0 = reads(w, groups);
    tokio::time::sleep(Duration::from_secs(secs)).await;
    reads(w, groups).iter().zip(&r0).map(|(a, b)| a - b).collect()
}

fn assert_idle(what: &str, groups: &[Group], got: &[u64]) {
    for (g, n) in groups.iter().zip(got) {
        assert!(
            *n <= IDLE,
            "{what}: with nothing changed the window visited {n} rows of {g:?} (at most {IDLE}: a marker; the fixture \
             has {ENTRIES} entries and their cells)"
        );
    }
}

/// Sleeps until `secs` after `start`.
async fn until(start: Instant, secs: u64) {
    let at = start + Duration::from_secs(secs);
    let now = Instant::now();
    if at > now {
        tokio::time::sleep(at - now).await;
    }
}

async fn catalog_builds(w: &W) -> u64 {
    w.metric("datumesh_catalog_builds_total").await.unwrap_or(0.0) as u64
}

async fn until_catalog_builds(w: &W, n: u64, secs: u64) -> u64 {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        let b = catalog_builds(w).await;
        if b >= n || Instant::now() > end {
            return b;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Polls `path` until `ok` holds of the reply (`secs` at most) and returns whether it did.
async fn until_page(w: &W, path: &str, secs: u64, ok: impl Fn(&Rep) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        let r = w.get(path).await;
        if ok(&r) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

// ---- (a) the catalogue pages ---------------------------------------------------------------------------------------

/// FAILS today: `catalog_view::rebuild` reads the whole catalogue (the entries and the job's cells) on every tick and
/// only then compares the generation. With `DATUMESH_CATALOG_REFRESH_SECS=1`, five idle seconds are five full reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn catalogue_refresh_with_nothing_changed_reads_no_catalogue_rows() {
    let fx = catalogue("i6-cat-idle");
    fx.probe().arm();
    let w = fx.serve(config(&vars(&["catalog"], &[("DATUMESH_CATALOG_REFRESH_SECS", "1")]), &[])).await;
    assert!(until_catalog_builds(&w, 1, 60).await >= 1, "the first catalogue build");
    // the index thread's first tick (at start) is over well before this; its next is 30 s after start
    tokio::time::sleep(Duration::from_secs(2)).await;
    let groups = [Group::Catalog, Group::Cells];
    let got = window(&w, &groups, 5).await;
    assert_idle("the catalogue refresh", &groups, &got);
    assert_eq!(catalog_builds(&w).await, 1, "nothing changed, nothing built");
}

/// Passes today (by design; the marker must keep it): an entry published after the first build, straight to the store,
/// is built once at the next tick, and the ticks after build nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn catalogue_refresh_after_a_publish_builds_once() {
    let fx = catalogue("i6-cat-once");
    fx.probe().arm();
    let w = fx.serve(config(&vars(&["catalog"], &[("DATUMESH_CATALOG_REFRESH_SECS", "1")]), &[])).await;
    assert!(until_catalog_builds(&w, 1, 60).await >= 1, "the first catalogue build");
    let name = relay_name("src9.org", "fresh");
    let mut l = function_lines(&name, 9);
    let f = l.remove(0);
    w.fx.publish(&[f], T3);
    w.fx.publish(&l, T4);
    assert_eq!(until_catalog_builds(&w, 2, 20).await, 2, "the new entry is built at the next tick");
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(catalog_builds(&w).await, 2, "built once: the ticks after it build nothing");
}

/// A change in flight when the marker is read is not lost (decided 28 Nov, after the second implementation). Another
/// connection changes a catalogue entry in a transaction it holds open across several ticks: the marker has moved, the
/// change is not yet visible. After it commits, the catalogue pages are built again within a few ticks, though no write
/// follows. Today the job records the moved marker at a tick during the transaction and never builds again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn catalogue_refresh_sees_a_change_that_was_in_flight_at_a_tick() {
    let fx = catalogue("i6-cat-flight");
    let w = fx.serve(config(&vars(&["catalog"], &[("DATUMESH_CATALOG_REFRESH_SECS", "1")]), &[])).await;
    assert!(until_catalog_builds(&w, 1, 60).await >= 1, "the first catalogue build");
    tokio::time::sleep(Duration::from_secs(2)).await;
    let name = relay_name("src0.org", "f000");
    // a facet change (the pages' generation covers facets; a function's description is not on the pages)
    let held = w.fx.probe().hold_open(&format!(
        "UPDATE catalog_entries SET facets = '{{\"domain\":[\"dom0\"],\"frequency\":[\"daily\"],\"measure\":[\"rate\"],\
         \"region\":[\"europe\"],\"thing\":[\"thing000\"]}}' WHERE name = '{name}';"
    ));
    tokio::time::sleep(Duration::from_secs(4)).await; // several ticks with the writer in flight
    let at_commit = catalog_builds(&w).await;
    held.commit();
    let after = until_catalog_builds(&w, at_commit + 1, 10).await;
    assert!(
        after > at_commit,
        "a change committed after a tick that saw the marker move is built within a few ticks ({at_commit} builds at the \
         commit, {after} after)"
    );
    tokio::time::sleep(Duration::from_secs(4)).await;
    let settled = catalog_builds(&w).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(catalog_builds(&w).await, settled, "once the writer has finished, the ticks build nothing more");
}

// ---- (b) the generic words of the index thread ---------------------------------------------------------------------

/// FAILS today: `find::reindex` reads up to `GENERIC_ENTRIES` catalogue entries for the generic words on every tick (at
/// start, then every 30 s). Then (passes today) after an entry is published, the next tick reads the catalogue again:
/// more than the idle tick did.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn generic_words_are_rebuilt_only_when_the_catalogue_moved() {
    let fx = catalogue("i6-generic");
    fx.probe().arm();
    let start = Instant::now();
    let w = fx.serve(config(&vars(&[], &[]), &[])).await;
    // the first tick at start; the second about 30 s later, inside this window
    until(start, 8).await;
    let groups = [Group::Catalog];
    let idle = window(&w, &groups, 37).await;
    assert_idle("the index thread's tick (the generic words)", &groups, &idle);
    // a change, then the third tick (about 60 s after start)
    publish_new(&w.fx, "fresh.org");
    let changed = window(&w, &groups, 30).await;
    assert!(
        changed[0] > idle[0],
        "after a new entry the tick read {} catalogue rows, an idle tick {}: the generic words are rebuilt when the \
         catalogue moved",
        changed[0],
        idle[0]
    );
}

// ---- (c) the value counts --------------------------------------------------------------------------------------------

/// FAILS today: with `DATUMESH_VALUE_COUNTS_SECS=1` the value counts are due on every tick of the index thread (30 s),
/// and `refresh_value_counts` reads every argument row of every catalogued function's cells. The window skips the first
/// refresh past the interval, which a restart runs (see the test after a restart).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn value_counts_with_nothing_changed_read_no_cells() {
    let fx = catalogue("i6-counts");
    fx.probe().arm();
    let start = Instant::now();
    let w = fx.serve(config(&vars(&[], &[("DATUMESH_VALUE_COUNTS_SECS", "1")]), &[])).await;
    // The marker is not seeded at start (decided 28 Nov), so the tick of about 30 s refreshes the counts and records
    // it; the window is the tick of about 60 s, the first with a recorded marker and nothing changed.
    until(start, 38).await;
    let groups = [Group::Cells, Group::KeyValues];
    let idle = window(&w, &groups, 37).await; // about 38 s to 75 s
    assert_idle("the value counts", &groups, &idle);
}

/// A version of a new cell of the catalogued function `name` on `day`, written straight to the store (a receipt, its cell
/// and its version, no catalogue write: the store's `writes` moves, its `catalogue` does not).
fn put_cell_only(fx: &Fx, name: &str, day: &str) {
    let (ns, f) = name.rsplit_once('/').unwrap();
    let hash = fx.hash_of(name);
    let date = datumesh_core::Scalar::from_lexical(datumesh_core::Type::Date, day).unwrap();
    let args = common::args(&[("date", date)]);
    let valid = args.clone();
    let cell = datumesh_core::Cell { ns: ns.into(), fn_name: f.into(), fn_hash: hash, args };
    let id = cell.id();
    let tx = "2026-11-15T12:00:05.000000Z";
    let r = datumesh_core::ReceiptBuilder::new()
        .cell(cell)
        .value(datumesh_core::Scalar::from_lexical(datumesh_core::Type::Number, "2").unwrap())
        .valid(valid)
        .asof(tx)
        .tx(tx)
        .issued(tx)
        .publisher(ns)
        .signer_host(HOST)
        .licence("CC0-1.0")
        .summary("Synthetic test data.")
        .sign(&fx.key)
        .unwrap_or_else(|e| panic!("the receipt: {e}"));
    let bytes = common::receipt_json(&r);
    let (store, h) = (fx.store.clone(), r.hash().to_string());
    common::on_thread(move || {
        store.put_receipt(&bytes).unwrap();
        store.put_version(&id, tx, &h).unwrap();
    });
}

/// FAILS today (the counts follow the catalogue only): a cell written with no catalogue write changes the cell counts, so
/// the value counts follow the store's `writes` too (decided 28 Nov), at most once per `DATUMESH_VALUE_COUNTS_SECS`
/// (40 s here). The index thread ticks at start and about every 30 s: a write at 5 s is counted at the tick of about 60 s
/// (the one of 30 s is inside the interval since start); a write at 75 s is not counted at the tick of 90 s (30 s since
/// the last refresh) but at the one of 120 s. A refresh reads every argument row of the catalogued cells (150 and more).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn value_counts_follow_cell_writes_at_most_once_per_interval() {
    let fx = catalogue("i6-counts-writes");
    fx.probe().arm();
    let start = Instant::now();
    let w = fx.serve(config(&vars(&[], &[("DATUMESH_VALUE_COUNTS_SECS", "40")]), &[])).await;
    let f0 = relay_name("src0.org", "f000");
    until(start, 5).await;
    put_cell_only(&w.fx, &f0, "2026-03-03");
    let groups = [Group::Cells];
    let early = window(&w, &groups, 49).await; // about 6 s to 55 s: the tick of 30 s
    assert_idle("the value counts within the interval since start", &groups, &early);
    let first = window(&w, &groups, 20).await; // to 75 s: the tick of 60 s
    assert!(
        first[0] >= ENTRIES as u64,
        "a cell was written and the interval had passed: the tick of 60 s read {} cell rows (a refresh reads {ENTRIES} \
         and more)",
        first[0]
    );
    put_cell_only(&w.fx, &f0, "2026-03-04");
    let inside = window(&w, &groups, 29).await; // about 76 s to 105 s: the tick of 90 s
    assert_idle("the value counts 30 s after their last refresh", &groups, &inside);
    let second = window(&w, &groups, 28).await; // to 133 s: the tick of 120 s
    assert!(second[0] >= ENTRIES as u64, "the second cell is counted once the interval passed: {} rows", second[0]);
}

/// FAILS today (the marker is seeded at start): a restart does not seed the value counts' marker, so the first refresh
/// after `DATUMESH_VALUE_COUNTS_SECS` runs even with nothing changed, as before 0.6.1 (decided 28 Nov). A first mesh
/// runs on the store and is dropped; the new mesh on the same store, with nothing written since, refreshes the counts at
/// the index thread's tick of about 30 s.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_a_restart_the_first_value_counts_refresh_runs_with_nothing_changed() {
    let fx = catalogue("i6-counts-restart");
    let cfg = config(&vars(&[], &[("DATUMESH_VALUE_COUNTS_SECS", "1")]), &[]);
    {
        let (store, key, cfg) = (fx.store.clone(), fx.key.clone(), cfg.clone());
        common::on_thread(move || {
            let m = datumesh_http::Mesh::builder(cfg, store)
                .signing_key(key)
                .clock(std::sync::Arc::new(FixedClock(common::readpath::MESH_NOW)))
                .build()
                .unwrap();
            std::thread::sleep(Duration::from_secs(2));
            drop(m);
        });
    }
    fx.probe().arm();
    let start = Instant::now();
    let w = fx.serve(cfg).await;
    until(start, 5).await;
    let groups = [Group::Cells];
    let got = window(&w, &groups, 37).await; // about 5 s to 42 s: the tick of 30 s
    assert!(
        got[0] >= ENTRIES as u64,
        "after a restart the value counts' first refresh past the interval read {} cell rows (a refresh reads {ENTRIES} \
         and more)",
        got[0]
    );
}

// ---- (c) the takeover lists ----------------------------------------------------------------------------------------

/// FAILS today: the takeover lists (the series' knobs) read every catalogue entry on every tick. Then (passes today) a
/// relayed function of a new domain, written straight to the store, is on `/takeover/<domain>` within a few ticks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn takeover_refresh_with_nothing_changed_reads_no_catalogue_rows() {
    let fx = catalogue("i6-takeover");
    fx.probe().arm();
    // "series" frees the takeover thread (it runs on the series' knobs); no series is configured
    let w = fx.serve(config(&vars(&["series"], &[("DATUMESH_SERIES_REFRESH_SECS", "1")]), &[])).await;
    assert!(until_page(&w, "/takeover/src0.org", 30, |r| r.status == 200).await, "the first takeover build");
    tokio::time::sleep(Duration::from_secs(2)).await;
    let groups = [Group::Catalog];
    let idle = window(&w, &groups, 5).await;
    assert_idle("the takeover refresh", &groups, &idle);
    let r = w.get("/takeover/fresh.org").await;
    assert_eq!(r.status, 404, "{}", r.text());
    let name = publish_new(&w.fx, "fresh.org");
    let found = until_page(&w, "/takeover/fresh.org", 15, |r| r.status == 200 && r.text().contains(&name)).await;
    assert!(found, "the new relayed function is listed at the next ticks");
}

// ---- (c) the series overview ---------------------------------------------------------------------------------------

const POLICY: &str = "mesh-test.datumesh.com/relay/ecb.europa.eu/policy_rate";

/// FAILS today: `series::rebuild` reads every configured series' cells (and dictionaries) on every tick. Then (passes
/// today) a cell of a new month, written straight to the store, is in the overview within a few ticks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn series_refresh_with_nothing_changed_reads_no_cells() {
    let fx = Fx::pg("i6-series");
    fx.publish(&[function_line(POLICY, &date_sig(), None)], T1);
    let mut lines = Vec::new();
    for m in 1..=11 {
        for d in 1..=28 {
            lines.push(relay_cell(POLICY, &format!("2025-{m:02}-{d:02}"), "4"));
        }
    }
    lines.push(
        json!({"catalog": POLICY, "kind": "function", "label": "Policy rate", "description": "The rate.",
        "examples": [], "dictionary": {}})
        .to_string(),
    );
    fx.publish(&lines, T2);
    let path = fx.dir.join("series.json");
    std::fs::write(
        &path,
        json!([{"function": POLICY, "granularity": "month", "date_arg": "date", "unit": "percent", "kind": "relayed"}])
            .to_string(),
    )
    .unwrap();
    let path = path.to_string_lossy().into_owned();
    fx.probe().arm();
    let w = fx
        .serve(config(
            &vars(&["series"], &[("DATUMESH_SERIES_REFRESH_SECS", "1"), ("DATUMESH_SERIES_FILE", &path)]),
            &[],
        ))
        .await;
    let overview = format!("/series/{POLICY}/");
    assert!(until_page(&w, &overview, 30, |r| r.status == 200).await, "the first overview build");
    let first = w.get(&overview).await.text();
    assert!(first.contains("2025-11") && !first.contains("2026-02"), "{first}");
    tokio::time::sleep(Duration::from_secs(2)).await;
    let groups = [Group::Cells, Group::KeyValues];
    let idle = window(&w, &groups, 5).await;
    assert_idle("the series refresh", &groups, &idle);
    w.fx.publish(&[relay_cell(POLICY, "2026-02-02", "4.25")], T3);
    let found = until_page(&w, &overview, 15, |r| r.status == 200 && r.text().contains("2026-02")).await;
    assert!(found, "the new month is in the overview at the next ticks");
}

// ---- (c) the object index ------------------------------------------------------------------------------------------

const K: &str = "mesh-test.datumesh.com/p061/idle/alpha";

/// FAILS today: the object index is built again whenever it is older than `DATUMESH_INDEX_SECS` (1 s here), reading
/// every `extent.keys` cell of every known class. Then (passes today) an object written straight to the store (with no
/// `stored_version_added`, as from another process) is described within a few ticks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn object_index_refresh_with_nothing_changed_reads_no_cells() {
    let fx = Fx::pg("i6-index");
    let cls = define_class(&fx, K, &[("members", Kind::Extent)]);
    fx.publish(&cells_of(&cls, "members", Kind::Extent, "E", 0..300), T2);
    fx.probe().arm();
    let w =
        fx.serve(config(&vars(&["index"], &[("DATUMESH_INDEX_SECS", "1")]), &[("a", &format!("{K}/members"))])).await;
    let r = w.describe_until_found(&cls.id("E00000", "Q")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    tokio::time::sleep(Duration::from_secs(2)).await;
    let groups = [Group::Cells];
    let idle = window(&w, &groups, 5).await;
    assert_idle("the object index refresh", &groups, &idle);
    let fresh = cls.id("E99999", "Q");
    let r = w.get(&format!("/describe/{fresh}")).await;
    assert_eq!(r.status, 404, "{}", r.text());
    put_extent_version(&w.fx, &cls, "members", "E99999", "2026-11-15T12:00:05.000000Z");
    let found = until_page(&w, &format!("/describe/{fresh}"), 15, |r| r.status == 200).await;
    assert!(found, "the new object is in the index at the next ticks");
}

// ---- (c) the find answers ------------------------------------------------------------------------------------------

/// FAILS today: the find answers (the summary and the empty query) are built again every 300 s (`FIND_REFRESH`, no
/// knob), reading the catalogue summary (every entry, every dictionary) and the open keys; and the index thread ticks
/// ten times in the window. With nothing changed, the window of 310 s reads no rows that grow with the data. (A much
/// longer interval also meets this: CONTRACT-patch-0.6.1 6b (c), where no change marker is available.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn find_refresh_with_nothing_changed_reads_no_rows_that_grow() {
    let fx = catalogue("i6-find");
    fx.probe().arm();
    let start = Instant::now();
    let w = fx.serve(config(&vars(&["find"], &[]), &[])).await;
    let r = w.get("/find?summary=1").await;
    assert_eq!(r.status, 200, "the first find build is made at start: {}", r.text());
    until(start, 5).await;
    let groups = [Group::Catalog, Group::KeyValues, Group::Cells];
    let idle = window(&w, &groups, 310).await;
    // a marker on each of eleven index ticks and one find tick
    for (g, n) in groups.iter().zip(&idle) {
        assert!(*n <= 3 * IDLE, "the find refresh and the index ticks: {n} rows of {g:?} in 310 idle seconds");
    }
}
