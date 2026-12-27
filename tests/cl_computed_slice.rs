//! 25 Dec 2026, track 7: a slice of a COMPUTED method whose open argument has its ids listed in the definition
//! (`extent`, SPEC 15.13 "Extents", 16.8) is answered at `/slice`, as a recorded method's is (5.6). Written from the
//! text of DESIGN-object-lists-and-slices.md 4.5 and QUESTION-for-build-7.md, before the source: today
//! `slice.rs:315-317` refuses it (`E_EVAL_UNAVAILABLE`), and `/cell` with a slice marker is `E_SLICE_AT_CELL`.
//!
//! The world is the question's: `ledger(line, as_at)` is recorded, `bs(line, as_at)` is worked out
//! (`ledger / div`, `div` recorded, 2 for every line) with its line names written in the definition (`extent` on
//! `line`, and `lo`..`hi` on `as_at`); the balance of a line is half its ledger figure.
//!
//! What the tests fix, and the names that are mine (every one provisional):
//! * **A member** is the envelope its own `/cell` read gives (`receipt`, `trust`, `fn_hash`), in key order, as a recorded
//!   slice's member is. How the members are evaluated: **each as its own question** (its own fuel, its own receipt), like
//!   the items of `POST /cells` (5.7), so the page does not fail as a whole at the fuel a single question passes.
//! * **A member without a value** (a fault, or an input it has not got) does not appear (5.6). Design 4.5: a page claims
//!   nothing about a total, so the answer must SAY what it left out, since a silent gap in a balance sheet is dangerous.
//!   Proposed, **provisional**: a page member `left_out` = `{"count": <n>, "reasons": {"<code>": <n>, ...}}`, counting the
//!   ids of this page that gave no member, by the fault or error code; absent (or count 0) when none. For CSV and Arrow
//!   the same count is the response header `x-datumesh-left-out` and the Arrow schema metadata key `left_out`.
//! * **The page**: `limit` bounds the members of a page, the cursor (`next`, `after`) is the recorded one's; a page the
//!   time budget (`DATUMESH_BUDGET_MS`) cuts short is still `200 ok`, with the members done and a `next` for the rest and
//!   at least one member (progress), never `pending` (5.6: `pending` is `E_ENVELOPE` there) and never a 5xx.
//! * **No ids**: a computed method's open argument without `extent` is refused with a message that names `extent` and
//!   `E_FORMULA_UNBOUNDED` (the define-time code of 15.13), a 4xx.
//! * **A range** over a date argument has no `/slice` form (5.6; stored: `E_PARSE_URI`), and stays so; a formula reads it.
//!
//! Not tested here: the receipt of the slice as a whole (there is none, design 4.5), a foreign host's computed slice
//! (refused as stored foreign slices are, `foreign.rs`), and the exact fuel cost of a member.

mod common;

use std::sync::Arc;

use arrow_array::{Array, StringArray};
use common::lite::*;
use common::pub031::{function_line, run, write};
use common::readpath::MESH_NOW;
use datumesh_http::{Config, Mesh};
use datumesh_store::Store;
use serde_json::{json, Value};

const LEDGER: &str = "mesh-test.datumesh.com/scratch_cs/ledger";
const DIV: &str = "mesh-test.datumesh.com/scratch_cs/div";
const BS: &str = "mesh-test.datumesh.com/scratch_cs/bs";
/// The same formula over arguments with no ids listed.
const BSX: &str = "mesh-test.datumesh.com/scratch_cs/bsx";
const T1: &str = "2026-11-15T12:00:01.000000Z";
/// The correction of `L0003`'s figure.
const T2: &str = "2026-11-15T12:00:02.000000Z";
/// Between the two.
const BETWEEN: &str = "2026-11-15T12:00:01.500000Z";
/// Before every figure.
const BEFORE_DATA: &str = "2026-11-15T12:00:00.500000Z";
const D30: &str = "2025-06-30";
const D29: &str = "2025-06-29";

const STR: &str = r#"{"type":"string","valid":false}"#;
const GBP: &str = r#"{"type":"number","unit":"GBP"}"#;

fn id(i: usize) -> String {
    format!("L{i:04}")
}

/// The half of `i` as the number's text.
fn half(i: usize) -> String {
    if i.is_multiple_of(2) {
        (i / 2).to_string()
    } else {
        format!("{}.5", i / 2)
    }
}

fn ledger_sig() -> String {
    format!(
        r#"{{"args":{{"as_at":{{"type":"date","valid":true}},"line":{STR}}},"order":["line","as_at"],"returns":{GBP}}}"#
    )
}

fn div_sig() -> String {
    format!(r#"{{"args":{{"line":{STR}}},"order":["line"],"returns":{{"type":"number","unit":"1"}}}}"#)
}

fn bs_sig(ids: &[String]) -> String {
    let list: Vec<String> = ids.iter().map(|i| format!("\"{i}\"")).collect();
    format!(
        r#"{{"args":{{"as_at":{{"extent":{{"hi":"{D30}","lo":"{D29}"}},"type":"date","valid":true}},"line":{{"extent":[{}],"type":"string","valid":false}}}},"order":["line","as_at"],"returns":{GBP}}}"#,
        list.join(",")
    )
}

fn bsx_sig() -> String {
    format!(
        r#"{{"args":{{"as_at":{{"type":"date","valid":true}},"line":{STR}}},"order":["line","as_at"],"returns":{GBP}}}"#
    )
}

fn formula_line(name: &str, source: &str, signature: &str) -> String {
    json!({"formula": name, "source": source, "signature": serde_json::from_str::<Value>(signature).unwrap()})
        .to_string()
}

fn cell(f: &str, args: Value, value: &str, tx: &str) -> String {
    json!({"cell": {"fn": f, "args": args}, "licence": "CC0-1.0", "summary": "Synthetic test data.",
        "value": {"type": "number", "value": value}, "tx": tx, "asof": tx})
    .to_string()
}

fn ledger_cell(line: &str, d: &str, value: &str, tx: &str) -> String {
    cell(LEDGER, json!({"line": {"type": "string", "value": line}, "as_at": {"type": "date", "value": d}}), value, tx)
}

fn div_cell(line: &str, value: &str) -> String {
    cell(DIV, json!({"line": {"type": "string", "value": line}}), value, T1)
}

/// What the world holds: lines `L0001..L<n>`, a line whose divisor is 0 (`fault`: `E_FORMULA_DIV_ZERO`) and one with no
/// ledger figure (`none`: its input is absent). Ledger at 2025-06-30: `i` for line `i`, line 3 corrected to 300 at `T2`;
/// at 2025-06-29: `10 i` for the even lines only.
struct Spec {
    n: usize,
    fault: String,
    none: String,
}

impl Spec {
    fn small() -> Spec {
        Spec { n: 10, fault: "LFAULT".into(), none: "LNONE".into() }
    }

    fn ids(&self) -> Vec<String> {
        let mut v: Vec<String> = (1..=self.n).map(id).collect();
        v.push(self.fault.clone());
        v.push(self.none.clone());
        v.sort();
        v
    }
}

/// A mesh on SQLite over the world, with the engine's fuel as given.
struct Srv {
    base: String,
    http: reqwest::Client,
    task: tokio::task::JoinHandle<()>,
    _lite: Lite,
}

impl Drop for Srv {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Srv {
    async fn raw(&self, path: &str) -> (u16, reqwest::header::HeaderMap, Vec<u8>) {
        let r = self.http.get(format!("{}{path}", self.base)).send().await.unwrap();
        (r.status().as_u16(), r.headers().clone(), r.bytes().await.unwrap().to_vec())
    }

    async fn get_any(&self, path: &str) -> (u16, Value) {
        let (s, _, b) = self.raw(path).await;
        (
            s,
            serde_json::from_slice(&b)
                .unwrap_or_else(|e| panic!("{path} is not JSON ({e}): {}", String::from_utf8_lossy(&b))),
        )
    }

    /// GET, 200, JSON.
    async fn get(&self, path: &str) -> Value {
        let (s, v) = self.get_any(path).await;
        assert_eq!(s, 200, "{path}: {v}");
        v
    }

    async fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        let r = self
            .http
            .post(format!("{}{path}", self.base))
            .header("content-type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .unwrap();
        let s = r.status().as_u16();
        (s, serde_json::from_slice(&r.bytes().await.unwrap()).unwrap_or(Value::Null))
    }
}

fn publish(lite: &Lite, label: &str, lines: &[String], now: &'static str) {
    let f = write(lite, label, lines);
    run(lite, &f, now).unwrap_or_else(|e| panic!("{label} refused: {e}"));
}

fn fill(label: &str, spec: &Spec) -> Lite {
    let lite = Lite::new(label);
    let ids = spec.ids();
    publish(
        &lite,
        "functions.jsonl",
        &[
            function_line(LEDGER, &ledger_sig(), None),
            function_line(DIV, &div_sig(), None),
            formula_line(BS, &format!("{LEDGER}(line: line, as_at: as_at) / {DIV}(line: line)"), &bs_sig(&ids)),
            formula_line(BSX, &format!("{LEDGER}(line: line, as_at: as_at) / {DIV}(line: line)"), &bsx_sig()),
        ],
        NOW,
    );
    let mut lines = Vec::new();
    for i in 1..=spec.n {
        lines.push(ledger_cell(&id(i), D30, &i.to_string(), T1));
        lines.push(div_cell(&id(i), "2"));
        if i.is_multiple_of(2) {
            lines.push(ledger_cell(&id(i), D29, &(10 * i).to_string(), T1));
        }
    }
    lines.push(ledger_cell(&spec.fault, D30, "7", T1));
    lines.push(div_cell(&spec.fault, "0"));
    lines.push(div_cell(&spec.none, "2"));
    publish(&lite, "run1.jsonl", &lines, T1);
    publish(&lite, "run2.jsonl", &[ledger_cell(&id(3), D30, "300", T2)], T2);
    lite
}

async fn serve(lite: Lite, cfg: impl FnOnce(&mut Config), fuel: Option<u64>) -> Srv {
    let mut config = Config::new(HOST);
    config.rate.enabled = false;
    cfg(&mut config);
    let shared: Arc<dyn Store + Send + Sync> = lite.store.clone();
    let mut b = Mesh::builder(config, shared).signing_key(lite.key.clone()).clock(Arc::new(FixedClock(MESH_NOW)));
    if let Some(f) = fuel {
        b = b.fuel(f);
    }
    let mesh = b.build().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = mesh.serve(listener, std::future::pending::<()>()).await;
    });
    Srv { base: format!("http://{addr}"), http: common::client(), task, _lite: lite }
}

async fn world() -> Srv {
    serve(fill("cs-small", &Spec::small()), |_| {}, None).await
}

fn slice_path(f: &str, rest: &str) -> String {
    format!("/slice/{f}?{rest}")
}

fn members(v: &Value) -> &Vec<Value> {
    v["members"].as_array().unwrap_or_else(|| panic!("no members: {v}"))
}

fn arg_of(m: &Value, k: &str) -> String {
    m["receipt"]["cell"]["args"][k]["value"].as_str().unwrap_or_else(|| panic!("no {k}: {m}")).to_string()
}

fn lines_of(v: &Value) -> Vec<String> {
    members(v).iter().map(|m| arg_of(m, "line")).collect()
}

fn value_of(m: &Value) -> String {
    m["receipt"]["value"].as_str().unwrap_or_else(|| panic!("no value: {m}")).to_string()
}

/// The count left out and the reasons the page gives (0 and null when it says nothing).
fn left_out(v: &Value) -> (u64, Value) {
    let o = &v["left_out"];
    (o["count"].as_u64().unwrap_or(0), o["reasons"].clone())
}

fn next_path(v: &Value) -> Option<String> {
    v["next"].as_str().map(|n| n.replacen(&format!("https://{HOST}"), "", 1))
}

// ---- the members --------------------------------------------------------------------------------------------------

/// Every member of the slice has its value and its signed receipt, and is what its own `/cell` read answers, in key
/// order; the receipt verifies (as a recorded member's does). Today: `E_EVAL_UNAVAILABLE`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_member_is_the_answer_of_its_own_cell_in_key_order() {
    let w = world().await;
    let v = w.get(&slice_path(BS, &format!("as_at={D30}&line=*"))).await;
    assert_eq!(v["outcome"], "ok", "a page envelope (5.6): {v}");
    let want: Vec<String> = (1..=10).map(id).collect();
    assert_eq!(lines_of(&v), want, "the ten lines with a value, ascending");
    let mut keys = datumesh_core::Keys::new();
    keys.insert_response(
        HOST,
        200,
        Some(&datumesh_http::keydoc::with_key(HOST, None, &common::key_for(HOST), K_FROM).unwrap()),
    );
    for (k, m) in members(&v).iter().enumerate() {
        let i = k + 1;
        assert_eq!(m["outcome"], "ok", "{m}");
        assert_eq!(arg_of(m, "as_at"), D30);
        // line 3 was corrected to 300 at T2
        let figure = if i == 3 { "150".to_string() } else { half(i) };
        assert_eq!(value_of(m), figure, "the member {}: {m}", id(i));
        let cell = w.get(&format!("/cell/{BS}?as_at={D30}&line={}", id(i))).await;
        assert_eq!(m["receipt"], cell["receipt"], "the member is its cell's receipt: {}", id(i));
        assert_eq!(m["trust"], cell["trust"], "{}", id(i));
        assert_eq!(m["fn_hash"], cell["fn_hash"], "{}", id(i));
        assert!(
            m["receipt"]["inputs"].as_array().is_some_and(|a| !a.is_empty()),
            "a worked-out figure names its inputs: {m}"
        );
    }
    let r = datumesh_core::verify(&serde_json::to_vec(&members(&v)[0]["receipt"]).unwrap(), &keys, None, None);
    assert!(r.ok, "{:?}", r.error());
    assert_eq!(v["fn_hash"], v["slice"]["fn_hash"], "the page names the function hash its name resolved to: {v}");
}

/// The page has the members of a recorded slice's page, beside the one new member that says what was left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_page_has_the_shape_of_a_recorded_page() {
    let w = world().await;
    let computed = w.get(&slice_path(BS, &format!("as_at={D30}&line=*"))).await;
    let recorded = w.get(&slice_path(LEDGER, &format!("as_at={D30}&line=*"))).await;
    let keys = |v: &Value| -> Vec<String> {
        let mut k: Vec<String> = v.as_object().unwrap().keys().filter(|k| *k != "left_out").cloned().collect();
        k.sort();
        k
    };
    assert_eq!(keys(&computed), keys(&recorded), "{computed}\n{recorded}");
    let mkeys = |m: &Value| -> Vec<String> {
        let mut k: Vec<String> = m.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    };
    assert_eq!(
        mkeys(&members(&computed)[0]),
        mkeys(&members(&recorded)[0]),
        "a member has the members of a recorded one"
    );
}

// ---- a member without a value -------------------------------------------------------------------------------------

/// `LFAULT` divides by 0 and `LNONE` has no ledger figure: neither appears (5.6), and the page SAYS two were left out,
/// and why. Each of them is not an `ok` answer at its own `/cell`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_that_faults_and_one_not_covered_are_left_out_and_counted() {
    let w = world().await;
    let v = w.get(&slice_path(BS, &format!("as_at={D30}&line=*"))).await;
    let got = lines_of(&v);
    assert!(!got.contains(&"LFAULT".to_string()) && !got.contains(&"LNONE".to_string()), "{got:?}");
    assert_eq!(got.len(), 10);
    let (count, reasons) = left_out(&v);
    assert_eq!(count, 2, "the page says how many ids gave no member: {v}");
    assert_eq!(reasons["E_FORMULA_DIV_ZERO"], 1, "and why: {v}");
    assert_eq!(reasons["not_covered"], 1, "a read of a cell with no value is not_covered (SPEC 15.11): {v}");
    for line in ["LFAULT", "LNONE"] {
        let (_, c) = w.get_any(&format!("/cell/{BS}?as_at={D30}&line={line}")).await;
        assert_ne!(c["outcome"], "ok", "{line}: {c}");
    }
    // a page with none left out says nothing of the kind
    let v = w.get(&slice_path(LEDGER, &format!("as_at={D30}&line=*"))).await;
    assert!(v.get("left_out").is_none(), "a recorded slice has no such member: {v}");
}

/// A page empty because nothing has a value yet still says what it left out: here every id (an empty balance sheet is
/// not a balance sheet of nothing).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_empty_page_says_how_many_were_left_out() {
    let w = world().await;
    let v = w.get(&slice_path(BS, &format!("as_at={D30}&line=*&asof={BEFORE_DATA}"))).await;
    assert_eq!(v["outcome"], "ok", "{v}");
    assert!(members(&v).is_empty(), "{v}");
    assert_eq!(left_out(&v).0, 12, "all twelve ids: {v}");
}

// ---- paging ---------------------------------------------------------------------------------------------------------

/// 1,200 members and two ids with no value, `limit=500` and then the default page (1,000): every member once, ascending,
/// across the pages by the cursor; the left-out count of the pages adds up to 2, each page naming its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pages_with_a_cursor_over_a_thousand_members() {
    let spec = Spec { n: 1200, fault: "L0100F".into(), none: "L0900N".into() };
    let w = serve(fill("cs-big", &spec), |c| c.budget = std::time::Duration::from_secs(120), None).await;
    let want: Vec<String> = (1..=1200).map(id).collect();
    for (query, min_pages) in [("limit=500", 3usize), ("", 2)] {
        let mut path = slice_path(BS, &format!("as_at={D30}&line=*{}{query}", if query.is_empty() { "" } else { "&" }));
        let (mut got, mut left, mut pages) = (Vec::new(), 0u64, 0usize);
        let mut per_page = Vec::new();
        loop {
            let v = w.get(&path).await;
            assert_eq!(v["outcome"], "ok", "{v}");
            let n = members(&v).len();
            assert!(n >= 1 && n <= if query.is_empty() { 1000 } else { 500 }, "page {pages}: {n} members");
            if let (Some(last), Some(first)) = (got.last(), members(&v).first()) {
                assert!(*last < arg_of(first, "line"), "the page starts after the last member before it");
            }
            let o = left_out(&v).0;
            per_page.push(o);
            left += o;
            got.extend(lines_of(&v));
            pages += 1;
            match next_path(&v) {
                Some(n) => path = n,
                None => break,
            }
        }
        assert!(pages >= min_pages, "{query}: {pages} pages");
        assert_eq!(got, want, "{query}: every member once, in order");
        assert_eq!(left, 2, "{query}: what the pages left out adds up: {per_page:?}");
        // the default page (1,000) holds both L0100F and L0900N; limit=500 only the first
        let first = if query.is_empty() { 2 } else { 1 };
        assert_eq!(per_page[0], first, "{query}: the first page names the faults in its range: {per_page:?}");
    }
}

// ---- an earlier asof, a bound argument, two open arguments ------------------------------------------------------

/// Between the two runs the figure of line 3 is still 3: the members as of an earlier `asof`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_earlier_asof_gives_the_members_as_they_were() {
    let w = world().await;
    let then = w.get(&slice_path(BS, &format!("as_at={D30}&line=*&asof={BETWEEN}"))).await;
    let now = w.get(&slice_path(BS, &format!("as_at={D30}&line=*"))).await;
    assert_eq!(value_of(&members(&then)[2]), "1.5", "{then}");
    assert_eq!(value_of(&members(&now)[2]), "150", "{now}");
    assert_eq!(lines_of(&then), lines_of(&now));
    assert_eq!(left_out(&then).0, 2);
    for m in members(&then) {
        assert!(m["receipt"]["asof"].as_str().unwrap_or("") <= BETWEEN, "{m}");
    }
    // and a following page keeps the asof (as a recorded one does): the first page's asof
    assert_eq!(then["fn_hash"], now["fn_hash"]);
}

/// A further bound argument gives another slice: at 2025-06-29 only the even lines have a ledger figure, so the odd ones
/// and the two oddities are left out: 5 members, 7 left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_further_bound_argument_gives_its_own_members() {
    let w = world().await;
    let v = w.get(&slice_path(BS, &format!("as_at={D29}&line=*"))).await;
    let want: Vec<String> = [2, 4, 6, 8, 10].iter().map(|i| id(*i)).collect();
    assert_eq!(lines_of(&v), want, "{v}");
    for m in members(&v) {
        assert_eq!(arg_of(m, "as_at"), D29);
    }
    assert_eq!(value_of(&members(&v)[0]), "10", "{v}");
    assert_eq!(left_out(&v).0, 7, "{v}");
}

/// Two open arguments: the members are the product of the two lists, in the order of 5.6 (the open arguments in ascending
/// name order, so `as_at` before `line`); 12 ids at two dates is 24 candidates, 10 + 5 with a value.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_open_arguments_are_listed_in_key_order() {
    let w = world().await;
    let v = w.get(&slice_path(BS, "as_at=*&line=*")).await;
    assert_eq!(v["outcome"], "ok", "{v}");
    let keys: Vec<(String, String)> = members(&v).iter().map(|m| (arg_of(m, "as_at"), arg_of(m, "line"))).collect();
    let mut want: Vec<(String, String)> = (2..=10).step_by(2).map(|i| (D29.to_string(), id(i))).collect();
    want.extend((1..=10).map(|i| (D30.to_string(), id(i))));
    assert_eq!(keys, want, "as_at first, then line");
    assert_eq!(left_out(&v).0, 24 - 15, "{v}");
}

// ---- a range, and an argument without ids -------------------------------------------------------------------------

/// A range has no `/slice` form, as for a recorded method (`E_PARSE_URI`, a 400): the same answer, not a fall-through to
/// a 5xx. A formula reads the range, and the sum is the two figures' (L0002: 20 / 2 + 2 / 2 = 11).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_range_over_a_date_argument_is_refused_as_for_a_recorded_method_and_calc_reads_it() {
    let w = world().await;
    let rec = w.get_any(&slice_path(LEDGER, &format!("as_at=[{D29}..{D30}]&line=*"))).await;
    let com = w.get_any(&slice_path(BS, &format!("as_at=[{D29}..{D30}]&line=L0002"))).await;
    assert_eq!(rec.0, 400, "{}", rec.1);
    assert_eq!((com.0, &com.1["error"]), (rec.0, &rec.1["error"]), "{}", com.1);
    let (s, v) =
        w.post("/x/calc", &json!({"formula": format!("sum({BS}(line: \"L0002\", as_at: [{D29}..{D30}]))")})).await;
    assert_eq!(s, 200, "{v}");
    let a = v.get("calculation").unwrap_or(&v);
    assert_eq!(a["value"], "11", "10 at the 29th and 1 at the 30th: {v}");
}

/// An open argument with no ids listed (`bsx`): a refusal, a 4xx, that says what to do (name `extent` in the definition);
/// not `E_EVAL_UNAVAILABLE`, which says nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_argument_without_ids_is_refused_and_the_message_says_what_to_do() {
    let w = world().await;
    let (s, b) = {
        let (s, _, b) = w.raw(&slice_path(BSX, &format!("as_at={D30}&line=*"))).await;
        (s, String::from_utf8_lossy(&b).into_owned())
    };
    assert!((400..500).contains(&s), "{s}: {b}");
    assert!(!b.contains("E_EVAL_UNAVAILABLE"), "{b}");
    assert!(b.contains("extent"), "the message names `extent`, what the definition lacks: {b}");
    assert!(b.contains("E_FORMULA_UNBOUNDED"), "{b}");
}

// ---- limits ---------------------------------------------------------------------------------------------------------

/// CSV and Arrow, as a recorded slice has them: the same members in key order, the same columns (the open arguments,
/// `value`, `type`, `receipt`, `tx`, `asof`: Arrow; `<open>,value,tx`: CSV), and the count left out in
/// `x-datumesh-left-out` (CSV) and the schema metadata `left_out` (Arrow).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn csv_and_arrow_are_as_for_a_recorded_slice() {
    let w = world().await;
    let json = w.get(&slice_path(BS, &format!("as_at={D30}&line=*"))).await;
    let (s, h, b) = w.raw(&slice_path(BS, &format!("as_at={D30}&line=*&format=csv"))).await;
    assert_eq!(s, 200, "{}", String::from_utf8_lossy(&b));
    assert!(h.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").starts_with("text/csv"), "{h:?}");
    assert_eq!(h.get("x-datumesh-left-out").and_then(|v| v.to_str().ok()), Some("2"), "{h:?}");
    let text = String::from_utf8(b).unwrap();
    let rows: Vec<&str> = text.split("\r\n").filter(|l| !l.is_empty()).collect();
    assert_eq!(rows[0], "line,value,tx", "{text}");
    assert_eq!(rows.len(), 11, "{text}");
    for (row, m) in rows[1..].iter().zip(members(&json)) {
        let want = format!("{},{},{}", arg_of(m, "line"), value_of(m), m["receipt"]["tx"].as_str().unwrap());
        assert_eq!(*row, want);
    }
    let (s, h, b) = w.raw(&slice_path(BS, &format!("as_at={D30}&line=*&format=arrow"))).await;
    assert_eq!(s, 200);
    assert_eq!(h.get("content-type").and_then(|v| v.to_str().ok()), Some("application/vnd.apache.arrow.stream"));
    let reader = arrow_ipc::reader::StreamReader::try_new(std::io::Cursor::new(&b), None).unwrap();
    let schema = reader.schema();
    let names: Vec<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
    assert_eq!(names, ["line", "value", "type", "receipt", "tx", "asof"]);
    assert_eq!(schema.metadata().get("left_out").map(String::as_str), Some("2"));
    let mut got = Vec::new();
    for batch in reader {
        let batch = batch.unwrap();
        let l = batch.column_by_name("line").unwrap().as_any().downcast_ref::<StringArray>().unwrap();
        let r = batch.column_by_name("receipt").unwrap().as_any().downcast_ref::<StringArray>().unwrap();
        for k in 0..l.len() {
            got.push((l.value(k).to_string(), r.value(k).to_string()));
        }
    }
    assert_eq!(
        got.iter().map(|g| g.0.clone()).collect::<Vec<_>>(),
        lines_of(&json),
        "the same members in the same order"
    );
    assert!(got.iter().all(|g| g.1.len() == 64), "a receipt hash each: {got:?}");
}

/// More members than the mesh allows a whole-slice answer (`DATUMESH_SLICE_MAX` = 4) or a page (`limit`): as a recorded
/// slice's, the first 4 rows and, with a `limit` and members after it, a `Link` to the rest; `limit` over the largest
/// page is clamped, not refused. The recorded slice of the same size is the control.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn more_members_than_allowed_behave_as_a_recorded_slice_does() {
    let w = serve(fill("cs-max", &Spec::small()), |c| c.slice_max = 4, None).await;
    for f in [LEDGER, BS] {
        let (s, h, b) = w.raw(&slice_path(f, &format!("as_at={D30}&line=*&format=csv"))).await;
        assert_eq!(s, 200, "{f}");
        let rows = String::from_utf8(b).unwrap().split("\r\n").filter(|l| !l.is_empty()).count();
        assert_eq!(rows, 1 + 4, "{f}: the header and slice_max rows");
        assert!(h.get("link").is_none(), "{f}: no limit asked, no Link");
        let (_, h, b) = w.raw(&slice_path(f, &format!("as_at={D30}&line=*&format=csv&limit=3"))).await;
        assert_eq!(String::from_utf8(b).unwrap().split("\r\n").filter(|l| !l.is_empty()).count(), 4, "{f}");
        let link = h.get("link").and_then(|v| v.to_str().ok()).unwrap_or_else(|| panic!("{f}: a Link: {h:?}"));
        assert!(link.contains("rel=\"next\"") && link.contains("after="), "{f}: {link}");
        let (s, _, _) = w.raw(&slice_path(f, &format!("as_at={D30}&line=*&limit=1000000"))).await;
        assert_eq!(s, 200, "{f}: a limit over the largest page is clamped");
    }
}

// ---- fuel and the time budget ----------------------------------------------------------------------------------------

/// The request's fuel is not shared by its members: each is evaluated as its own question. Find the least fuel one member
/// passes alone (a different, unevaluated cell for each try), serve at four times it and ask for 200 members: all of them
/// answer. (As one evaluation they would run out after about four.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_page_does_not_fail_at_the_fuel_a_single_member_passes() {
    let spec = Spec { n: 220, fault: "LFAULT".into(), none: "LNONE".into() };
    let lite = fill("cs-fuel", &spec);
    let shared: Arc<dyn Store + Send + Sync> = lite.store.clone();
    let mut least = None;
    for (try_no, fuel) in (0..).map(|k| 1u64 << k).take(20).enumerate() {
        let mut config = Config::new(HOST);
        config.rate.enabled = false;
        let mesh = Mesh::builder(config, shared.clone())
            .signing_key(lite.key.clone())
            .clock(Arc::new(FixedClock(MESH_NOW)))
            .fuel(fuel)
            .build()
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let _ = mesh.serve(listener, std::future::pending::<()>()).await;
        });
        let r = common::client()
            .get(format!("http://{addr}/cell/{BS}?as_at={D30}&line={}", id(try_no + 1)))
            .send()
            .await
            .unwrap();
        let ok = r.status().as_u16() == 200;
        task.abort();
        if ok {
            least = Some(fuel);
            break;
        }
    }
    let least = least.expect("a single member passes at some fuel up to 2^19");
    let w = serve(lite, |c| c.budget = std::time::Duration::from_secs(120), Some(least * 4)).await;
    let v = w.get(&slice_path(BS, &format!("as_at={D30}&line=*&limit=1000"))).await;
    assert_eq!(members(&v).len(), 220, "fuel {} per question, 220 questions: {}", least * 4, left_out(&v).0);
    assert_eq!(left_out(&v).0, 2, "only the two oddities are left out, not members for want of fuel: {v}");
}

/// The time budget (`DATUMESH_BUDGET_MS`, here 1 ms) cannot make the page fail: it is cut short, `200 ok`, with the
/// members that were done (at least one) and a `next` for the rest; following `next` gives every member once, in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_the_budget_cuts_short_continues_at_next_and_never_fails() {
    let spec = Spec { n: 60, fault: "LFAULT".into(), none: "LNONE".into() };
    let w = serve(fill("cs-budget", &spec), |c| c.budget = std::time::Duration::from_millis(1), None).await;
    let mut path = slice_path(BS, &format!("as_at={D30}&line=*&limit=60"));
    let (mut got, mut first_len, mut pages, mut left) = (Vec::new(), None, 0, 0);
    loop {
        let (s, v) = w.get_any(&path).await;
        assert_eq!((s, v["outcome"].as_str()), (200, Some("ok")), "never pending, never a 5xx: {v}");
        assert!(!members(&v).is_empty(), "at least one member a page, or the walk would not end: {v}");
        first_len.get_or_insert(members(&v).len());
        got.extend(lines_of(&v));
        left += left_out(&v).0;
        pages += 1;
        assert!(pages < 200, "the walk ends");
        match next_path(&v) {
            Some(n) => path = n,
            None => break,
        }
    }
    assert!(
        first_len.unwrap() < 60 && pages > 1,
        "1 ms is not enough for 60 signed members: {first_len:?} in {pages} pages"
    );
    let want: Vec<String> = (1..=60).map(id).collect();
    assert_eq!(got, want);
    assert_eq!(left, 2);
}

// ---- recorded slices unchanged -----------------------------------------------------------------------------------------

/// The recorded slice of the same world is what it was: its page has exactly `members`, `outcome`, `slice` (and `fn_hash`),
/// no `left_out`; each member is its cell's answer; its CSV is byte for byte `line,value,tx` and one row each (`tx` the
/// publish's, line 3's the correction's); its Arrow has the columns of 0.5.1. Passes today and must keep passing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recorded_slices_are_unchanged_byte_for_byte() {
    let w = world().await;
    let v = w.get(&slice_path(LEDGER, &format!("as_at={D30}&line=*"))).await;
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert!(keys.iter().all(|k| ["fn_hash", "members", "outcome", "slice"].contains(&k.as_str())), "{keys:?}");
    assert!(v.get("left_out").is_none() && v.get("next").is_none(), "{v}");
    // the 10 lines with a ledger figure and LFAULT, which has one (7)
    assert_eq!(members(&v).len(), 11, "{v}");
    for m in members(&v) {
        let cell = w.get(&format!("/cell/{LEDGER}?as_at={D30}&line={}", arg_of(m, "line"))).await;
        assert_eq!(m["receipt"], cell["receipt"]);
        assert_eq!(m["trust"], cell["trust"]);
    }
    let (s, h, b) = w.raw(&slice_path(LEDGER, &format!("as_at={D30}&line=*&format=csv"))).await;
    assert_eq!(s, 200);
    assert!(h.get("x-datumesh-left-out").is_none(), "{h:?}");
    let mut want = String::from("line,value,tx\r\n");
    for i in 1..=10 {
        let (value, tx) = if i == 3 { ("300".to_string(), T2) } else { (i.to_string(), T1) };
        want.push_str(&format!("{},{value},{tx}\r\n", id(i)));
    }
    want.push_str(&format!("LFAULT,7,{T1}\r\n"));
    assert_eq!(String::from_utf8(b).unwrap(), want);
    let (_, _, b) = w.raw(&slice_path(LEDGER, &format!("as_at={D30}&line=*&format=arrow"))).await;
    let reader = arrow_ipc::reader::StreamReader::try_new(std::io::Cursor::new(&b), None).unwrap();
    let schema = reader.schema();
    let names: Vec<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
    assert_eq!(names, ["line", "value", "type", "receipt", "tx", "asof"]);
    assert!(schema.metadata().get("left_out").is_none(), "{:?}", schema.metadata());
    // a stored-slice read twice is the same bytes
    let (_, _, again) = w.raw(&slice_path(LEDGER, &format!("as_at={D30}&line=*&format=arrow"))).await;
    assert_eq!(again, b);
}
