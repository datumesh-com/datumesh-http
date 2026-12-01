//! http 0.6.3, CONTRACT-docs-fixes-item4 "Decided 1 Dec, after the 0.6.2 rehearsal: http 0.6.3". Written first; the
//! tests marked FAILS fail on 0.6.2 until the patch.
//!
//! # 1. The key check costs nothing on a call that answers rows
//!
//! The not-held check (`E_KEY_NOT_HELD`) runs only when the answer has no members. A call with a correct bound key
//! that answers rows makes exactly the member reads 0.6.1 made: one slice read (`slice_page`), the answer's own.
//!
//! The seam: `datumesh_store::Store` is sealed (store 0.3.0 on), so no counting `Store` wrapper can be written; the
//! store's slice reads are counted in the database instead, by the probe of `common/h0410.rs` (PostgreSQL, CI's
//! `DATABASE_URL`): [`Probe::statements`]`(Group::Cells, Some(true))` is the number of statements that read cell rows
//! and name `cell_args`, i.e. the number of `slice_page` calls (one statement each on PostgreSQL: the request's slice
//! keys lead with a bound or ranged argument, so no planner probe statement runs). No new public API is needed.
//! The count of each call is pinned to 1, and to the count of the same call with the key open (`tenor=*`, which
//! runs no key check on any version). 0.6.2 makes 2 for the bound key (the probe with the date open, limit 1, then
//! the answer's read).
//!
//! Routes: `/x/interval` in json, csv and arrow; `/slice` in csv and arrow (the JSON slice has no key check).
//!
//! # 2. A miss on an interval lists `held` from the asked range
//!
//! `held` is read from the members in the interval's `from`..`to` with the key open first: the distinct values there,
//! at most 64, in key order. A value held only outside the range is not listed when the range has members. The miss
//! is still decided over every date: a value held only outside the range answers `200` and empty, not 404.
//!
//! # 3. The bounded scan
//!
//! When the asked range has no members (and on `/slice`, whose date is open: the range is the whole function), `held`
//! comes from at most 10,000 members of the function read in key order. Pinned by behaviour, not by a constant: a
//! function `codes(code, date)` (key order: `code`, then `date`) holds `A` at 9,999 dates, then `B` at one, then `C`
//! at one. The first 10,000 members in key order are the 9,999 `A`s and the `B`: `held` is `["A","B"]`. A scan of
//! fewer than 10,000 members would miss `B`; a scan of more (0.6.2 reads them all) would list `C`.
//! Choice pinned here: `/slice` csv with `date=*` is bounded the same way (its "range" is the whole function).

mod common;
#[path = "common/h0410.rs"]
mod h0410;

use common::lite::*;
use common::pub031::{function_line, T2};
use h0410::*;
use serde_json::{json, Value};

const PY: &str = "mesh-test.datumesh.com/p063/rates/par_yield";
const CODES: &str = "mesh-test.datumesh.com/p063/rates/codes";
const ARROW_TYPE: &str = "application/vnd.apache.arrow.stream";

fn py_sig() -> String {
    r#"{"args":{"date":{"type":"date","valid":true},"tenor":{"type":"string","valid":false}},"order":["tenor","date"],"returns":{"type":"number","unit":"1"}}"#.to_string()
}
fn codes_sig() -> String {
    r#"{"args":{"code":{"type":"string","valid":false},"date":{"type":"date","valid":true}},"order":["code","date"],"returns":{"type":"number","unit":"1"}}"#.to_string()
}

fn cell(f: &str, key: &str, kv: &str, date: &str, value: &str) -> String {
    let mut args = serde_json::Map::new();
    args.insert(key.to_string(), json!({"type": "string", "value": kv}));
    args.insert("date".to_string(), json!({"type": "date", "value": date}));
    json!({"cell": {"fn": f, "args": Value::Object(args)}, "licence": "CC0-1.0", "summary": "Synthetic test data.",
        "value": {"type": "number", "value": value}})
    .to_string()
}

/// par_yield: 1Y, 2Y and 10Y on 2026-03-02 and 2026-03-03; 30Y on 2025-06-02 only; 5Y on 2026-04-01 only.
fn py_cells() -> Vec<String> {
    let mut v = Vec::new();
    for date in ["2026-03-02", "2026-03-03"] {
        for (tenor, value) in [("1Y", "2.1"), ("2Y", "2.2"), ("10Y", "2.75")] {
            v.push(cell(PY, "tenor", tenor, date, value));
        }
    }
    v.push(cell(PY, "tenor", "30Y", "2025-06-02", "3.1"));
    v.push(cell(PY, "tenor", "5Y", "2026-04-01", "2.5"));
    v
}

/// The date `days` days after 1990-01-01 (proleptic Gregorian).
fn date_after(days: i64) -> String {
    // days from 1970-01-01, then the civil date (H. Hinnant's algorithm)
    let z = 7305 + days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The scan bound pinned by behaviour.
const SCAN: usize = 10_000;

/// codes: `A` at `SCAN - 1` dates from 1990-01-01, then `B` and `C` at 2000-01-03.
fn codes_cells() -> Vec<String> {
    let mut v: Vec<String> = (0..SCAN as i64 - 1).map(|i| cell(CODES, "code", "A", &date_after(i), "1")).collect();
    v.push(cell(CODES, "code", "B", "2000-01-03", "2"));
    v.push(cell(CODES, "code", "C", "2000-01-03", "3"));
    v
}

fn series_json() -> String {
    json!([
        {"function": PY, "granularity": "month", "date_arg": "date", "column_arg": "tenor", "unit": "percent", "kind": "relayed"},
        {"function": CODES, "granularity": "month", "date_arg": "date", "column_arg": "code", "unit": "percent", "kind": "relayed"},
    ])
    .to_string()
}

/// Publishes the functions, then `cells`, into `fx`.
fn publish(fx: &Fx, cells: &[String]) {
    fx.publish(&[function_line(PY, &py_sig(), None), function_line(CODES, &codes_sig(), None)], NOW);
    fx.publish(cells, T2);
}

/// Serves `fx` with the series file; every background build held back, so that only the request reads the store.
async fn serve(fx: Fx) -> W {
    let p = fx.dir.join("series.json");
    std::fs::write(&p, series_json()).unwrap();
    let series = p.to_string_lossy().into_owned();
    let mut vars: Vec<(&str, &str)> = held(&[]);
    vars.push(("DATUMESH_CATALOG_FIRST_BUILD_DELAY_SECS", "3600"));
    vars.push(("DATUMESH_SERIES_FILE", series.as_str()));
    let cfg = config(&vars, &[]);
    fx.serve(cfg).await
}

fn interval(f: &str, query: &str) -> String {
    format!("/x/interval/{f}?{query}")
}
fn slice(f: &str, query: &str) -> String {
    format!("/slice/{f}?{query}")
}

fn csv_rows(r: &Rep) -> usize {
    r.text().split("\r\n").filter(|l| !l.is_empty()).count().saturating_sub(1)
}

fn arrow_rows(r: &Rep) -> usize {
    let reader = arrow_ipc::reader::StreamReader::try_new(std::io::Cursor::new(&r.body), None)
        .unwrap_or_else(|e| panic!("not an Arrow stream ({e}): {}", r.text()));
    reader.map(|b| b.unwrap().num_rows()).sum()
}

/// The rows of an answer in any form (json interval, csv, arrow).
fn rows(r: &Rep) -> usize {
    let ct = r.header("content-type").unwrap_or_default();
    if ct.starts_with("text/csv") {
        csv_rows(r)
    } else if ct.starts_with(ARROW_TYPE) {
        arrow_rows(r)
    } else {
        r.json()["members"].as_array().map_or(0, Vec::len)
    }
}

/// 404 `E_KEY_NOT_HELD` with exactly this `held`.
fn assert_not_held(r: &Rep, what: &str, arg: &str, value: &str, held: &[&str]) {
    assert_eq!(r.status, 404, "{what}: {} {}", r.status, r.text());
    let body: Value =
        serde_json::from_slice(&r.body).unwrap_or_else(|e| panic!("{what}: the body is not JSON ({e}): {}", r.text()));
    assert_eq!(
        body,
        json!({"outcome": "not_covered", "error": "E_KEY_NOT_HELD", "arg": arg, "value": value, "held": held}),
        "{what}"
    );
}

// ---- 1. a call that answers rows makes one member read -------------------------------------------------------------

/// The slice reads (statements naming `cell_args`) of one GET, with its reply.
async fn reads_of(w: &W, path: &str) -> (u64, Rep) {
    let before = w.fx.probe().statements(Group::Cells, Some(true));
    let r = w.get(path).await;
    let after = w.fx.probe().statements(Group::Cells, Some(true));
    (after - before, r)
}

/// FAILS on 0.6.2 (2 reads: the not-held probe, then the answer's read). Every form of `/x/interval` and the CSV and
/// Arrow `/slice`, with a correct bound key that answers rows, make exactly one slice read, as the same call with the
/// key open does (and as 0.6.1 did).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_with_a_correct_key_that_answers_rows_makes_exactly_one_member_read() {
    let fx = Fx::pg("p063-cost");
    publish(&fx, &py_cells());
    fx.probe().arm();
    fx.probe().arm_statements(&[Group::Cells]);
    let w = serve(fx).await;

    let mut calls: Vec<(String, String, usize)> = Vec::new();
    for form in ["", "&format=json", "&format=csv", "&format=arrow"] {
        calls.push((
            interval(PY, &format!("tenor=10Y&from=2026-03-01&to=2026-03-31{form}")),
            interval(PY, &format!("tenor=*&from=2026-03-01&to=2026-03-31{form}")),
            2,
        ));
    }
    for form in ["&format=csv", "&format=arrow"] {
        calls.push((slice(PY, &format!("date=*&tenor=10Y{form}")), slice(PY, &format!("date=*&tenor=*{form}")), 2));
    }

    let mut wrong = Vec::new();
    for (bound, open, want_rows) in &calls {
        let (n_open, r) = reads_of(&w, open).await;
        assert_eq!(r.status, 200, "{open}: {}", r.text());
        assert!(rows(&r) > *want_rows, "{open}: the open key answers every tenor: {}", r.text());
        let (n_bound, r) = reads_of(&w, bound).await;
        assert_eq!(r.status, 200, "{bound}: {}", r.text());
        assert_eq!(rows(&r), *want_rows, "{bound}: the two dates of 10Y: {}", r.text());
        assert_eq!(n_open, 1, "{open}: the call with the key open makes one slice read");
        if n_bound != 1 || n_bound != n_open {
            wrong.push(format!("{bound}: {n_bound} slice reads (the key open: {n_open})"));
        }
    }
    assert!(
        wrong.is_empty(),
        "a call that answers rows makes exactly one member read; the key check runs only when the answer has no \
         members:\n{}",
        wrong.join("\n")
    );
}

// ---- 2. held from the asked range ----------------------------------------------------------------------------------

/// FAILS on 0.6.2 (held is read over the whole function: 30Y and 5Y are listed). A miss on an interval lists the
/// values of the asked range only, in every form.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_miss_on_an_interval_lists_held_from_the_asked_range() {
    let fx = Fx::lite("p063-range");
    publish(&fx, &py_cells());
    let w = serve(fx).await;
    for form in ["", "&format=json", "&format=csv", "&format=arrow"] {
        // March 2026 holds 1Y, 2Y and 10Y; 30Y (2025-06-02) and 5Y (2026-04-01) are outside it
        let path = interval(PY, &format!("tenor=10y&from=2026-03-01&to=2026-03-31{form}"));
        let r = w.get(&path).await;
        assert_not_held(&r, &path, "tenor", "10y", &["10Y", "1Y", "2Y"]);
        // one day of it
        let path = interval(PY, &format!("tenor=10y&from=2026-03-03&to=2026-03-03{form}"));
        let r = w.get(&path).await;
        assert_not_held(&r, &path, "tenor", "10y", &["10Y", "1Y", "2Y"]);
        // June 2025 holds 30Y only
        let path = interval(PY, &format!("tenor=10y&from=2025-06-01&to=2025-06-30{form}"));
        let r = w.get(&path).await;
        assert_not_held(&r, &path, "tenor", "10y", &["30Y"]);
    }
}

/// Passes on 0.6.2 too (kept by 0.6.3): a value held only outside the asked range is not a miss: `200`, empty.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_value_held_only_outside_the_range_still_answers_200_and_empty() {
    let fx = Fx::lite("p063-outside");
    publish(&fx, &py_cells());
    let w = serve(fx).await;
    for tenor in ["30Y", "5Y"] {
        for form in ["", "&format=json", "&format=csv", "&format=arrow"] {
            let path = interval(PY, &format!("tenor={tenor}&from=2026-03-01&to=2026-03-31{form}"));
            let r = w.get(&path).await;
            assert_eq!(r.status, 200, "{path}: {}", r.text());
            assert_eq!(rows(&r), 0, "{path}: {}", r.text());
        }
    }
}

// ---- 3. the bounded scan -------------------------------------------------------------------------------------------

/// FAILS on 0.6.2 (every member is read: `C` is listed). With no member in the asked range, `held` comes from the
/// first 10,000 members of the function in key order: `A` (9,999 members) and `B`, not `C`. The same on `/slice` csv
/// and arrow, whose date is open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_member_in_the_range_held_comes_from_at_most_10000_members_in_key_order() {
    let fx = Fx::lite("p063-scan");
    publish(&fx, &codes_cells());
    let w = serve(fx).await;
    // the control: the fixture is what the test says (C is held, after 10,000 members in key order)
    let r = w.get(&interval(CODES, "code=C&from=2000-01-01&to=2000-01-31&format=csv")).await;
    assert_eq!((r.status, csv_rows(&r)), (200, 1), "{}", r.text());
    let r = w.get(&slice(CODES, "date=*&code=A&format=csv")).await;
    assert_eq!((r.status, csv_rows(&r)), (200, SCAN - 1), "the 9,999 members of A");

    let want = ["A", "B"];
    for form in ["", "&format=json", "&format=csv", "&format=arrow"] {
        // 1980 holds nothing
        let path = interval(CODES, &format!("code=a&from=1980-01-01&to=1980-12-31{form}"));
        let r = w.get(&path).await;
        assert_not_held(&r, &path, "code", "a", &want);
    }
    for form in ["&format=csv", "&format=arrow"] {
        let path = slice(CODES, &format!("date=*&code=a{form}"));
        let r = w.get(&path).await;
        assert_not_held(&r, &path, "code", "a", &want);
    }
}
