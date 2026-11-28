//! http 0.6.1, CONTRACT-patch-0.6.1 item 7 (revised 7a, decided 28 Nov): `/x/calc` over a slice larger than one page
//! reads the members in keyset pages of 1,000 with one receipt read per page, keeps a receipt's trust label by hash
//! across requests, and reads the members of a slice key once per `Run`; the answers do not change. Written first;
//! the counting tests FAIL until then (today: one receipt read per member, and a slice read per mention).
//!
//! On PostgreSQL (`DATABASE_URL`) with the probe of `common/h0410.rs` (the store is sealed, so there is no counting
//! wrapper): [`Probe::arm_statements`] records each statement that visits a row of `receipts` or of the cell tables,
//! and whether its text names `cell_args` (the slice read joins `receipts` for the members' values, so a statement on
//! `receipts` that does not name `cell_args` is a receipt lookup by hash: `receipt` or `receipts_many`).
//!
//! Fixture: `F(site)`, 2,500 stored cells `S00000`..`S02499` (more than two pages), the value of `S0i` is `i % 10`;
//! the even ones carry a `source` (trust `relayed`), the odd ones none (trust `primary`). The expected lineage is built
//! from the store: the members of `F(site: *)` in sort-key order (`slice_page`), each with its receipt, as today's
//! answer lists them (computed with a 120 s budget, as the rehearsal did).
//!
//! What is not tested here, and why:
//! * the fuel limit: the fuel is a constant of 10,000,000 (`calc::FUEL`), so a slice over it needs ten million cells.
//!   The refusal of the time budget is tested instead (`E_EVAL_BUDGET`, the same code and envelope as today).
//! * the 1 s target of 7b: a timing, measured in the rehearsal on the copy of production, not in a test.

mod common;
#[path = "common/h0410.rs"]
mod h0410;

use common::lite::*;
use common::pub031::{function_line, T2};
use common::readpath::MESH_NOW;
use datumesh_core::Arg;
use h0410::*;
use serde_json::{json, Value};

const F: &str = "mesh-test.datumesh.com/p061/calc/rate";
const MEMBERS: usize = 2_500;
/// The page of the slice walk (CONTRACT-patch-0.6.1 7a (i)).
const PAGE: usize = 1_000;
/// A budget no run of the fixture reaches (the rehearsal's large budget).
const LARGE_BUDGET_MS: &str = "120000";

fn sig() -> String {
    r#"{"args":{"site":{"type":"string","valid":false}},"order":["site"],"returns":{"type":"number","unit":"1"}}"#
        .to_string()
}

fn site(i: usize) -> String {
    format!("S{i:05}")
}

fn member_line(i: usize) -> String {
    let mut v = json!({"cell": {"fn": F, "args": {"site": {"type": "string", "value": site(i)}}}, "licence": "CC0-1.0",
        "summary": "Synthetic test data.", "value": {"type": "number", "value": (i % 10).to_string()}});
    if i.is_multiple_of(2) {
        v["source"] = json!({"name": "ecb.europa.eu", "url": "https://ecb.europa.eu/data",
            "retrieved": "2026-01-01T00:00:00.000000Z", "takeover": format!("https://{HOST}/takeover/ecb.europa.eu")});
    }
    v.to_string()
}

/// The fixture's store: `F` and its 2,500 cells.
fn fixture(label: &str) -> Fx {
    let fx = Fx::pg(label);
    fx.publish(&[function_line(F, &sig(), None)], NOW);
    let lines: Vec<String> = (0..MEMBERS).map(member_line).collect();
    fx.publish(&lines, T2);
    fx
}

/// The mesh over the fixture: the background builds held back, the given budget.
async fn serve(fx: Fx, budget_ms: &str) -> W {
    let mut vars = held(&[]);
    vars.push(("DATUMESH_CATALOG_FIRST_BUILD_DELAY_SECS", "3600"));
    vars.push(("DATUMESH_BUDGET_MS", budget_ms));
    vars.push(("DATUMESH_RATE_CALC_PER_IP", "1000000"));
    fx.serve(config(&vars, &[])).await
}

async fn calc(w: &W, formula: &str) -> Rep {
    w.post("/x/calc", &json!({ "formula": formula })).await
}

fn count_formula() -> String {
    format!("count({F}(site: *))")
}

/// A formula that reads the slice twice (as `bank_rate_change` does).
fn twice_formula() -> String {
    format!("sum({F}(site: *)) + sum({F}(site: *))")
}

/// The answer's members, at the top level or under `calculation`.
fn ans(v: &Value) -> &Value {
    v.get("calculation").unwrap_or(v)
}

/// The lineage today's `/x/calc` gives for a read of `F(site: *)` as of the mesh's now: each member in sort-key order,
/// with the receipt that answers, the publisher (the host) and the trust label of its receipt.
fn expected_lineage(fx: &Fx) -> Vec<Value> {
    let store = fx.store.clone();
    let hash = fx.hash_of(F);
    let (ns, f) = F.rsplit_once('/').unwrap();
    let sv = json!({"ns": ns, "fn": f, "fn_hash": hash, "args": {"site": "*"}}).to_string();
    let slice = datumesh_core::Slice::from_value(&datumesh_core::json::parse(sv.as_bytes()).unwrap()).unwrap();
    let members = common::on_thread(move || store.slice_page(&slice, MESH_NOW, None, 10 * MEMBERS).unwrap());
    assert_eq!(members.len(), MEMBERS, "the fixture's slice");
    members
        .iter()
        .map(|m| {
            let Some(Arg::Value(s)) = m.cell.args.get("site") else { panic!("a member without its site") };
            let s = s.lexical().to_string();
            let i: usize = s[1..].parse().unwrap();
            let trust = if i.is_multiple_of(2) { "relayed" } else { "primary" };
            json!({"call": format!("{F}(site: \"{s}\")"), "args": {"site": s}, "receipt": m.version.receipt_hash,
                "publisher": HOST, "trust": trust})
        })
        .collect()
}

fn lineage_of(r: &Rep) -> Vec<Value> {
    ans(&r.json())["lineage"].as_array().unwrap_or_else(|| panic!("no lineage: {}", r.text())).clone()
}

fn assert_lineage(r: &Rep, want: &[Value], what: &str) {
    let got = lineage_of(r);
    assert_eq!(got.len(), want.len(), "{what}: the lineage lists {} entries, the slice has {}", got.len(), want.len());
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert_eq!(g, w, "{what}: lineage entry {i}");
    }
}

fn value_of(r: &Rep) -> String {
    assert_eq!(r.status, 200, "{}", r.text());
    ans(&r.json())["value"].as_str().unwrap_or_else(|| panic!("no value: {}", r.text())).to_string()
}

// ---- 7c: the same answers, cold and warm --------------------------------------------------------------------------

/// Passes today (by design: it pins today's answer, computed with the large budget): the value, every lineage entry in
/// sort-key order with its receipt and trust label, for `count` and for a formula that reads the slice twice, on a cold
/// mesh and again warm (the trust labels then come from the cache), byte for byte the same JCS.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calc_over_a_slice_of_several_pages_gives_todays_full_answer_cold_and_warm() {
    let fx = fixture("i7-answer");
    let want = expected_lineage(&fx);
    let w = serve(fx, LARGE_BUDGET_MS).await;
    let cold = calc(&w, &count_formula()).await;
    assert_eq!(value_of(&cold), MEMBERS.to_string());
    assert_lineage(&cold, &want, "count, cold");
    let warm = calc(&w, &count_formula()).await;
    assert_eq!(warm.status, 200, "{}", warm.text());
    assert_eq!(warm.text(), cold.text(), "count: the warm answer is the cold one, byte for byte");
    // the sum of i % 10 over 2,500 members is 11,250; twice that
    let twice = calc(&w, &twice_formula()).await;
    assert_eq!(value_of(&twice), "22500");
    assert_lineage(&twice, &want, "a formula that reads the slice twice (each member listed once)");
    let again = calc(&w, &twice_formula()).await;
    assert_eq!(again.text(), twice.text(), "the slice read twice: the same answer again");
}

// ---- 7a (i), (ii): receipts by page, and none on a warm run --------------------------------------------------------

/// FAILS today: a cold `count` over 2,500 members reads each member's receipt with its own statement (2,500 lookups).
/// The contract: one `receipts_many` per page of 1,000, so at most ceil(2,500 / 1,000) = 3 lookups, plus 2 to spare; a
/// warm second run reads no receipt (the trust labels are cached by receipt hash).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calc_reads_receipts_by_page_and_none_when_warm() {
    let fx = fixture("i7-receipts");
    fx.probe().arm();
    fx.probe().arm_statements(&[Group::Receipts, Group::Cells]);
    let w = serve(fx, LARGE_BUDGET_MS).await;
    let before = w.fx.probe().statements(Group::Receipts, Some(false));
    let cold = calc(&w, &count_formula()).await;
    assert_eq!(value_of(&cold), MEMBERS.to_string());
    let cold_lookups = w.fx.probe().statements(Group::Receipts, Some(false)) - before;
    let bound = MEMBERS.div_ceil(PAGE) as u64 + 2;
    assert!(
        cold_lookups <= bound,
        "a cold count over {MEMBERS} members made {cold_lookups} receipt lookups; by page it is at most {bound}"
    );
    // the slice itself was read (the probe counts): at least one statement naming cell_args
    assert!(w.fx.probe().statements(Group::Cells, Some(true)) >= 1, "the probe saw no slice read");
    let before = w.fx.probe().statements(Group::Receipts, Some(false));
    let warm = calc(&w, &count_formula()).await;
    assert_eq!(warm.text(), cold.text());
    let warm_lookups = w.fx.probe().statements(Group::Receipts, Some(false)) - before;
    assert_eq!(warm_lookups, 0, "a warm count read {warm_lookups} receipts: the trust labels are cached by hash");
}

// ---- 7a (iii): a slice key's members once per Run ------------------------------------------------------------------

/// FAILS today: `sum(F(site: *)) + sum(F(site: *))` reads the slice twice (two walks of `slice_page`). The contract:
/// within one `Run` the members of a slice key are remembered, so the formula that names the slice twice makes as many
/// slice reads as `count` alone (one walk of 3 pages).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calc_reads_the_members_of_a_slice_once_per_run() {
    let fx = fixture("i7-once");
    fx.probe().arm();
    fx.probe().arm_statements(&[Group::Cells]);
    let w = serve(fx, LARGE_BUDGET_MS).await;
    let s0 = w.fx.probe().statements(Group::Cells, Some(true));
    let once = calc(&w, &count_formula()).await;
    assert_eq!(value_of(&once), MEMBERS.to_string());
    let s1 = w.fx.probe().statements(Group::Cells, Some(true));
    let twice = calc(&w, &twice_formula()).await;
    assert_eq!(value_of(&twice), "22500");
    let s2 = w.fx.probe().statements(Group::Cells, Some(true));
    let (one, two) = (s1 - s0, s2 - s1);
    assert!(one >= 1, "the probe saw no slice read");
    assert!(
        two <= one,
        "the formula that names the slice twice made {two} slice reads, count alone {one}: the members of a slice key \
         are read once per Run"
    );
}

// ---- refusals unchanged ---------------------------------------------------------------------------------------------

/// Passes today (by design): past the mesh's budget the calculation is refused with `E_EVAL_BUDGET` (503, no job), the
/// same code and envelope as today. (The fuel limit cannot be reached at test sizes; see the module documentation.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calc_over_the_budget_is_still_e_eval_budget() {
    let fx = fixture("i7-budget");
    let w = serve(fx, "1").await;
    for formula in [count_formula(), twice_formula()] {
        let r = calc(&w, &formula).await;
        assert_eq!(r.status, 503, "{formula}: {}", r.text());
        assert_eq!(r.json()["error"], "E_EVAL_BUDGET", "{formula}: {}", r.text());
        assert_eq!(r.json()["outcome"], "error", "{formula}: {}", r.text());
        assert!(r.json().get("pending").is_none(), "{formula}: no job: {}", r.text());
    }
}

/// Passes today (by design): a member whose receipt is not found when it is looked up by hash (here the receipt of
/// `S01500`, on the second page, is hidden from every statement but the slice read: the store's foreign key keeps the
/// row) is still `CalcError::Store`, which `/x/calc` answers as today: the `error` envelope with `E_EVAL_UNAVAILABLE`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_receipt_is_still_a_store_error() {
    let fx = fixture("i7-missing");
    let want = expected_lineage(&fx);
    let hidden =
        want.iter().find(|e| e["args"]["site"] == site(1500)).and_then(|e| e["receipt"].as_str()).unwrap().to_string();
    fx.probe().arm();
    fx.probe().hide_receipt(&hidden);
    let w = serve(fx, LARGE_BUDGET_MS).await;
    let r = calc(&w, &count_formula()).await;
    assert_eq!(r.status, 503, "{}", r.text());
    assert_eq!(r.json()["outcome"], "error", "{}", r.text());
    assert_eq!(r.json()["error"], "E_EVAL_UNAVAILABLE", "{}", r.text());
}
