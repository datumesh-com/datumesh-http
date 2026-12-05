//! The freshness walk on the mesh path (item 8; RULINGS-2026-11-30 "3 Dec, later", item 3;
//! CONTRACT-freshness-walk.md). Written first: FAILS on http 0.6.3 with engine 0.7.0.
//!
//! A public request for a deep held computed cell costs the mesh statements independent of the cell's depth,
//! after a restart (a new `Mesh` on the same database: an empty memo and receipt cache), and as of a past time
//! (a mesh never memoises a past read). On 0.6.3 the engine walks the cell's whole input graph on each such
//! request: about 2 statements for each computed cell under it and 2 for each stored one (REPORT-item8-diagnosis.md).
//!
//! The case, as formulas published on the mesh: `rate(m)` stored for m = 0..=240,
//! `chain(m) = if(m = 0, rate(0), chain(m - 1) + rate(m))`, `top(m) = chain(m) + 100`.
//!
//! Counted on PostgreSQL (`DATABASE_URL`) with the probe of `common/h0410.rs` (the store is sealed: no counting
//! wrapper): the statements that visit a row of the cell tables (`cells`, `cell_args`, `versions`,
//! `computed_versions`) or of `receipts`, each statement once per group. Whatever tables a fix adds, the request
//! still reads the held version (one of these statements at least), so the count stays a fair measure of the walk;
//! storage is checked over every table.

mod common;
#[path = "common/h0410.rs"]
mod h0410;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::lite::*;
use common::pub031::{function_line, T1, T2};
use common::readpath::MESH_NOW;
use datumesh_http::Mesh;
use h0410::*;
use serde_json::json;

const NSF: &str = "mesh-test.datumesh.com/fw";
const DEEPEST: u32 = 240;
/// A past time: after every publication (T2), before the mesh's clock (MESH_NOW).
const PAST: &str = "2026-11-15T18:00:00.000000Z";

fn f(name: &str) -> String {
    format!("{NSF}/{name}")
}

fn sig() -> String {
    r#"{"args":{"m":{"type":"number","unit":"1","valid":false}},"order":["m"],"returns":{"type":"number","unit":"1"}}"#
        .to_string()
}

fn rate_line(m: u32) -> String {
    json!({"cell": {"fn": f("rate"), "args": {"m": {"type": "number", "value": m.to_string()}}}, "licence": "CC0-1.0",
        "summary": "Synthetic test data.", "value": {"type": "number", "value": (m % 7 + 1).to_string()}})
    .to_string()
}

fn formula_line(name: &str, source: &str) -> String {
    json!({"formula": f(name), "source": source, "signature": serde_json::from_str::<serde_json::Value>(&sig()).unwrap()})
        .to_string()
}

fn chain_value(m: u32) -> u32 {
    (0..=m).map(|k| k % 7 + 1).sum()
}

fn fixture() -> Fx {
    let fx = Fx::pg("fwdeep");
    fx.publish(&[function_line(&f("rate"), &sig(), None)], NOW);
    fx.publish(&(0..=DEEPEST).map(rate_line).collect::<Vec<_>>(), T1);
    let rate = f("rate");
    let chain = f("chain");
    fx.publish(
        &[
            formula_line("chain", &format!("if(m = 0, {rate}(m: 0), {chain}(m: m - 1) + {rate}(m: m))")),
            formula_line("top", &format!("{chain}(m: m) + 100")),
        ],
        T2,
    );
    fx
}

fn cfg() -> datumesh_http::Config {
    let mut vars = held(&[]);
    vars.push(("DATUMESH_CATALOG_FIRST_BUILD_DELAY_SECS", "3600"));
    vars.push(("DATUMESH_BUDGET_MS", "120000"));
    config(&vars, &[])
}

/// A mesh on the fixture's store, as after a restart: a new `Mesh`, nothing in memory.
struct Served {
    base: String,
    http: reqwest::Client,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Served {
    async fn get(&self, path: &str) -> (u16, String) {
        let r = self.http.get(format!("{}{path}", self.base)).send().await.unwrap();
        let status = r.status().as_u16();
        (status, r.text().await.unwrap())
    }
}

async fn start(fx: &Fx) -> Served {
    let (store, key) = (fx.store.clone(), fx.key.clone());
    let mesh = common::on_thread(move || {
        Mesh::builder(cfg(), store).signing_key(key).clock(Arc::new(FixedClock(MESH_NOW))).build().unwrap()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = mesh.serve(listener, std::future::pending::<()>()).await;
    });
    Served { base: format!("http://{addr}"), http: common::client(), task }
}

fn statements(p: &Probe) -> u64 {
    p.statements(Group::Cells, None) + p.statements(Group::Receipts, None)
}

/// Rows of every table, as the mesh's role cannot read the probe's own: counted as the database owner.
fn all_rows(fx: &Fx) -> BTreeMap<String, i64> {
    let url = fx.probe().db_url.clone();
    common::on_thread(move || {
        let cfg: datumesh_store::pg_unstable::postgres::Config = url.parse().unwrap();
        let mut c = cfg.connect(datumesh_store::pg_unstable::postgres::NoTls).unwrap();
        let tables: Vec<String> = c
            .query(
                "SELECT tablename FROM pg_tables WHERE schemaname = 'public' AND tablename NOT LIKE 'probe_%' \
                 ORDER BY tablename",
                &[],
            )
            .unwrap()
            .iter()
            .map(|r| r.get(0))
            .collect();
        tables
            .into_iter()
            .map(|t| {
                let n: i64 = c.query_one(&format!("SELECT count(*) FROM \"{t}\""), &[]).unwrap().get(0);
                (t, n)
            })
            .collect()
    })
}

fn value_of(body: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_else(|e| panic!("not JSON ({e}): {body}"));
    v["value"]
        .as_str()
        .map(str::to_string)
        .or_else(|| v["receipt"]["value"].as_str().map(str::to_string))
        .unwrap_or_else(|| panic!("no value: {body}"))
}

/// FAILS on 0.6.3: after a restart, a current request for held top(240) walks its graph; so does a past one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_public_request_for_a_deep_held_cell_costs_the_same_after_a_restart() {
    let fx = fixture();
    let paths: Vec<(String, String)> = [1, DEEPEST]
        .iter()
        .flat_map(|m| {
            [
                (format!("current top({m})"), format!("/cell/{}/top({m})", NSF)),
                (format!("past top({m})"), format!("/cell/{}/top({m})?asof={PAST}", NSF)),
            ]
        })
        .collect();
    // hold top(1) and top(240): current reads on a first mesh
    let mut held = BTreeMap::new();
    {
        let first = start(&fx).await;
        for m in [1, DEEPEST] {
            let (status, body) = first.get(&format!("/cell/{NSF}/top({m})")).await;
            assert_eq!(status, 200, "{body}");
            assert_eq!(value_of(&body), (chain_value(m) + 100).to_string());
            held.insert(m, body);
        }
    }
    let probe = fx.probe();
    probe.arm();
    probe.arm_statements(&[Group::Cells, Group::Receipts]);
    let rows = all_rows(&fx);
    let mut n = BTreeMap::new();
    for (name, path) in &paths {
        // a restart before each request: nothing in memory
        let mesh = start(&fx).await;
        let before = statements(probe);
        let (status, body) = mesh.get(path).await;
        assert_eq!(status, 200, "{name}: {body}");
        let m: u32 = name.rsplit_once('(').unwrap().1.trim_end_matches(')').parse().unwrap();
        assert_eq!(value_of(&body), (chain_value(m) + 100).to_string(), "{name}");
        if name.starts_with("current") {
            assert_eq!(body, held[&m], "{name}: the held answer, byte for byte");
        }
        n.insert(name.clone(), statements(probe) - before);
    }
    // a past request again on the same mesh (never memoised)
    let mesh = start(&fx).await;
    mesh.get(&format!("/cell/{NSF}/top({DEEPEST})?asof={PAST}")).await;
    let before = statements(probe);
    let (status, _) = mesh.get(&format!("/cell/{NSF}/top({DEEPEST})?asof={PAST}")).await;
    assert_eq!(status, 200);
    n.insert("past top(240) again".into(), statements(probe) - before);
    assert_eq!(all_rows(&fx), rows, "a public request for a held cell stores nothing: {n:?}");
    for (deep, shallow) in [
        ("current top(240)", "current top(1)"),
        ("past top(240)", "past top(1)"),
        ("past top(240) again", "past top(1)"),
    ] {
        assert!(n[deep] <= 2 * n[shallow], "{deep} <= 2x {shallow}: statements {n:?}");
    }
}
