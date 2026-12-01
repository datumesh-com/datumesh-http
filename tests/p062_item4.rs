//! http 0.6.2, CONTRACT-docs-fixes-item4 items f and g (the user's list of 1 Dec). Written first; FAIL until then.
//!
//! # f. An explanation beside open counterexamples on `/fn/<name>`
//!
//! When the function has at least one open counterexample, the tests section of the HTML page says, beside the
//! counterexamples line (between the tests section's start and its "Each test" list):
//! * what a counterexample is: the words "a counterexample is", and that it is the mesh's "own test" of the
//!   function that fails ("fail"), in spec 7.3's terms ("open counterexample");
//! * each open one's detail (the stored `last_detail`) and when it was last run (the stored `last_run_at`, as the
//!   store gives it, e.g. `2026-11-20T08:00:00.000000Z`);
//! * how it "clears": it is rerun when the cells are republished ("republish"), and an operator can rerun it with
//!   `datumesh-mesh rerun-tests <name>` (the function's full name).
//!
//! The JSON form (`?format=json`) carries the same facts: each of this mesh's own open counterexamples
//! (`signer` the mesh's host) has `detail` and `last_run_at` beside `signer` and `case`.
//!
//! Choice pinned here: with zero counterexamples the explanation is ABSENT (neither "a counterexample is" nor
//! "rerun-tests" appears on the page).
//!
//! # g. `E_KEY_NOT_HELD` for a bound key value with no member (the contract's "Decided 1 Dec")
//!
//! * The CSV and Arrow forms of `/slice` and every form (json, csv, arrow) of `/x/interval`, with a bound string key
//!   value that has no member at any date, answer `404` with exactly the JSON body
//!   `{"outcome":"not_covered","error":"E_KEY_NOT_HELD","arg":<name>,"value":<given, decoded>,"held":[...]}`,
//!   `held` at most 64 values in key order (strings by code point, 15.13), content type `application/json`, for the
//!   CSV and Arrow forms too.
//! * Spellings: `10y` (held `10Y`) and `10 Y` (`10%20Y`).
//! * A real key with no member in the asked range stays `200` and empty.
//! * The JSON `/slice` (the protocol route) with such a value stays a `200` empty slice (spec 5.6).
//! * A wrong parameter name keeps its 400: `E_ARG_UNKNOWN` on `/slice`, `E_PARSE_URI` on `/x/interval`.
//!
//! Fixture: a stored `par_yield(tenor, date)` with tenors 1Y, 2Y, 10Y on 2026-03-02 and 2026-03-03, and 30Y on
//! 2025-06-02 only; a stored `wide(code, date)` with 70 codes; both listed in the series file (month pages).

#[path = "common/calculus.rs"]
mod calculus;
mod common;
#[path = "common/publish4.rs"]
mod publish4;

use calculus::{case_id, cell_line, num, test_line};
use common::lite::*;
use common::pub031::{function_line, run, write};
use common::readpath::*;
use datumesh_http::Config;
use datumesh_store::Store;
use publish4::Reply4;
use serde_json::{json, Value};

const PY: &str = "mesh-test.datumesh.com/p062/rates/par_yield";
const WIDE: &str = "mesh-test.datumesh.com/p062/rates/wide";
const ARROW_TYPE: &str = "application/vnd.apache.arrow.stream";

fn py_sig() -> String {
    r#"{"args":{"date":{"type":"date","valid":true},"tenor":{"type":"string","valid":false}},"order":["tenor","date"],"returns":{"type":"number","unit":"1"}}"#.to_string()
}
fn wide_sig() -> String {
    r#"{"args":{"code":{"type":"string","valid":false},"date":{"type":"date","valid":true}},"order":["code","date"],"returns":{"type":"number","unit":"1"}}"#.to_string()
}

fn py_cell(tenor: &str, date: &str, value: &str) -> String {
    cell_line(PY, json!({"tenor": {"type": "string", "value": tenor}, "date": {"type": "date", "value": date}}), value)
}
fn wide_cell(code: &str, date: &str, value: &str) -> String {
    cell_line(WIDE, json!({"code": {"type": "string", "value": code}, "date": {"type": "date", "value": date}}), value)
}

fn py_call(tenor: &str, date: &str) -> String {
    format!("{PY}(date: {date}, tenor: \"{tenor}\")")
}
fn py_test(tenor: &str, date: &str, want: &str) -> String {
    test_line(PY, &py_call(tenor, date), None, None, num(want))
}

/// The held tenors in key order (strings by code point).
const HELD: [&str; 4] = ["10Y", "1Y", "2Y", "30Y"];

fn lines() -> Vec<String> {
    let mut v = vec![function_line(PY, &py_sig(), None), function_line(WIDE, &wide_sig(), None)];
    for (date, cells) in [
        ("2026-03-02", [("1Y", "2.1"), ("2Y", "2.2"), ("10Y", "2.75")]),
        ("2026-03-03", [("1Y", "2.15"), ("2Y", "2.25"), ("10Y", "2.8")]),
    ] {
        for (tenor, value) in cells {
            v.push(py_cell(tenor, date, value));
        }
    }
    v.push(py_cell("30Y", "2025-06-02", "3.1"));
    for i in 0..70 {
        v.push(wide_cell(&format!("C{i:03}"), "2026-03-02", &format!("{i}.5")));
    }
    // three tests of par_yield, all passing when run
    v.push(py_test("10Y", "2026-03-02", "2.75"));
    v.push(py_test("1Y", "2026-03-02", "2.1"));
    v.push(py_test("2Y", "2026-03-03", "2.25"));
    v
}

fn series_json() -> String {
    json!([
        {"function": PY, "granularity": "month", "date_arg": "date", "column_arg": "tenor", "unit": "percent", "kind": "relayed"},
        {"function": WIDE, "granularity": "month", "date_arg": "date", "column_arg": "code", "unit": "percent", "kind": "relayed"},
    ])
    .to_string()
}

/// The fixture published, then served with the series file; `tamper` runs on the store before serving.
async fn served(label: &str, tamper: impl FnOnce(&Lite)) -> Served {
    let lite = Lite::new(label);
    let f = write(&lite, "fixture.jsonl", &lines());
    run(&lite, &f, NOW).unwrap_or_else(|e| panic!("fixture refused: {e}"));
    tamper(&lite);
    let p = lite.path("series.json");
    std::fs::write(&p, series_json()).unwrap();
    let series = p.to_string_lossy().into_owned();
    let cfg = Config::from_vars(move |k| match k {
        "DATUMESH_HOST" => Some(HOST.to_string()),
        "DATUMESH_SERIES_FILE" => Some(series.clone()),
        _ => None,
    })
    .unwrap();
    build_served(lite, Some(cfg), |c| c.rate.enabled = false).await
}

async fn fetch(m: &Served, path: &str, headers: &[(&str, &str)]) -> Reply4 {
    publish4::get(m, path, headers).await
}

fn slice(f: &str, query: &str) -> String {
    format!("/slice/{f}?{query}")
}
fn interval(f: &str, query: &str) -> String {
    format!("/x/interval/{f}?{query}")
}

/// The spellings of the contract: (as written in the URL, as the mesh reads it).
const SPELLINGS: [(&str, &str); 2] = [("10y", "10y"), ("10%20Y", "10 Y")];

/// 404, `application/json`, and exactly the `E_KEY_NOT_HELD` body.
fn assert_not_held(r: &Reply4, what: &str, arg: &str, value: &str, held: &[String]) {
    assert_eq!(r.status, 404, "{what}: {} {}", r.status, r.text());
    let ct = r.header("content-type").unwrap_or_default();
    assert!(ct.starts_with("application/json"), "{what}: the body is JSON, whatever the form: {ct:?}");
    let body: Value =
        serde_json::from_slice(&r.body).unwrap_or_else(|e| panic!("{what}: the body is not JSON ({e}): {}", r.text()));
    assert_eq!(
        body,
        json!({"outcome": "not_covered", "error": "E_KEY_NOT_HELD", "arg": arg, "value": value, "held": held}),
        "{what}"
    );
}

fn held_py() -> Vec<String> {
    HELD.iter().map(|s| s.to_string()).collect()
}

fn csv_lines(r: &Reply4) -> Vec<String> {
    r.text().split("\r\n").filter(|l| !l.is_empty()).map(str::to_string).collect()
}

fn arrow_rows(r: &Reply4) -> usize {
    let reader = arrow_ipc::reader::StreamReader::try_new(std::io::Cursor::new(&r.body), None)
        .unwrap_or_else(|e| panic!("not an Arrow stream ({e}): {}", r.text()));
    reader.map(|b| b.unwrap().num_rows()).sum()
}

// ---- g: /slice in CSV and Arrow ------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn g_slice_csv_and_arrow_with_a_key_value_that_has_no_member_answer_404_key_not_held() {
    let m = served("p062-g-slice", |_| {}).await;
    // the control: the held spelling answers rows
    let r = fetch(&m, &slice(PY, "date=*&tenor=10Y&format=csv"), &[]).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(csv_lines(&r).len(), 3, "a header and two rows: {}", r.text());
    for (written, read) in SPELLINGS {
        let q = format!("date=*&tenor={written}");
        let r = fetch(&m, &slice(PY, &format!("{q}&format=csv")), &[]).await;
        assert_not_held(&r, &format!("/slice csv tenor={written}"), "tenor", read, &held_py());
        let r = fetch(&m, &slice(PY, &format!("{q}&format=arrow")), &[]).await;
        assert_not_held(&r, &format!("/slice format=arrow tenor={written}"), "tenor", read, &held_py());
        let r = fetch(&m, &slice(PY, &q), &[("accept", ARROW_TYPE)]).await;
        assert_not_held(&r, &format!("/slice Accept: arrow tenor={written}"), "tenor", read, &held_py());
    }
}

// ---- g: /x/interval in every form ----------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn g_interval_in_json_csv_and_arrow_with_a_key_value_that_has_no_member_answers_404_key_not_held() {
    let m = served("p062-g-interval", |_| {}).await;
    let r = fetch(&m, &interval(PY, "tenor=10Y&from=2026-03-01&to=2026-03-31&format=csv"), &[]).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(csv_lines(&r).len(), 3, "the control: a header and two rows: {}", r.text());
    // Since 0.6.3 an interval's `held` comes from the asked range (CONTRACT-docs-fixes-item4, "after the 0.6.2
    // rehearsal"): March 2026 holds 10Y, 1Y and 2Y; 30Y (2025-06-02 only) is outside it.
    let held_in_march: Vec<String> = ["10Y", "1Y", "2Y"].iter().map(|s| s.to_string()).collect();
    for (written, read) in SPELLINGS {
        for form in ["", "&format=json", "&format=csv", "&format=arrow"] {
            let path = interval(PY, &format!("tenor={written}&from=2026-03-01&to=2026-03-31{form}"));
            let r = fetch(&m, &path, &[]).await;
            assert_not_held(&r, &path, "tenor", read, &held_in_march);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn g_held_lists_at_most_64_values_in_key_order() {
    let m = served("p062-g-held64", |_| {}).await;
    let first64: Vec<String> = (0..64).map(|i| format!("C{i:03}")).collect();
    let r = fetch(&m, &slice(WIDE, "code=c001&date=*&format=csv"), &[]).await;
    assert_not_held(&r, "/slice csv code=c001", "code", "c001", &first64);
    let r = fetch(&m, &interval(WIDE, "code=c001&from=2026-03-01&to=2026-03-31&format=csv"), &[]).await;
    assert_not_held(&r, "/x/interval csv code=c001", "code", "c001", &first64);
}

// ---- g: what stays as it is ----------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn g_a_real_key_with_no_member_in_the_asked_range_stays_200_and_empty() {
    let m = served("p062-g-range", |_| {}).await;
    // 30Y is held (2025-06-02) but has nothing in March 2026
    let q = "tenor=30Y&from=2026-03-01&to=2026-03-31";
    let r = fetch(&m, &interval(PY, q), &[]).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.json()["members"], json!([]), "{}", r.text());
    let r = fetch(&m, &interval(PY, &format!("{q}&format=csv")), &[]).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert!(r.header("content-type").unwrap_or_default().starts_with("text/csv"));
    assert_eq!(csv_lines(&r).len(), 1, "the header only: {}", r.text());
    let r = fetch(&m, &interval(PY, &format!("{q}&format=arrow")), &[]).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.header("content-type").as_deref(), Some(ARROW_TYPE));
    assert_eq!(arrow_rows(&r), 0);
    // and in its own range it answers its member
    let r = fetch(&m, &interval(PY, "tenor=30Y&from=2025-06-01&to=2025-06-30&format=csv"), &[]).await;
    assert_eq!(csv_lines(&r).len(), 2, "{}", r.text());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn g_the_json_slice_with_a_key_value_that_has_no_member_stays_an_empty_slice() {
    let m = served("p062-g-json-slice", |_| {}).await;
    for (written, _) in SPELLINGS {
        let path = slice(PY, &format!("date=*&tenor={written}"));
        let r = fetch(&m, &path, &[("accept", "application/json")]).await;
        assert_eq!(r.status, 200, "{path}: {}", r.text());
        let v = r.json();
        assert_eq!(v["outcome"], "ok", "{path}: {v}");
        assert_eq!(v["members"], json!([]), "{path}: an empty slice is a valid protocol answer (5.6): {v}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn g_a_wrong_parameter_name_keeps_its_400() {
    let m = served("p062-g-names", |_| {}).await;
    for form in ["", "&format=csv", "&format=arrow"] {
        let path = slice(PY, &format!("date=*&tenr=10Y{form}"));
        let r = fetch(&m, &path, &[]).await;
        assert_eq!(r.status, 400, "{path}: {}", r.text());
        assert_eq!(r.json()["error"], "E_ARG_UNKNOWN", "{path}: {}", r.text());
    }
    for form in ["", "&format=json", "&format=csv", "&format=arrow"] {
        let path = interval(PY, &format!("tenr=10Y&from=2026-03-01&to=2026-03-31{form}"));
        let r = fetch(&m, &path, &[]).await;
        assert_eq!(r.status, 400, "{path}: {}", r.text());
        assert_eq!(r.json()["error"], "E_PARSE_URI", "{path}: {}", r.text());
    }
}

// ---- f: the explanation beside open counterexamples ----------------------------------------------------------------

const RUN_FAIL: &str = "2026-11-20T08:00:00.000000Z";
const RUN_ERROR: &str = "2026-11-21T09:30:00.000000Z";
const DETAIL_FAIL: &str = "gave 2.70, expected 2.75";
const DETAIL_ERROR: &str = "par_yield is not stored at 2026-11-21";

fn hash_of(lite: &Lite, name: &str) -> String {
    lite.store.resolve_binding(name, END).unwrap().unwrap_or_else(|| panic!("{name} is unbound")).fn_hash
}

/// Two of par_yield's three tests recorded as open counterexamples: one fail, one error.
fn two_open(lite: &Lite) {
    let hash = hash_of(lite, PY);
    let fail = case_id(&py_test("10Y", "2026-03-02", "2.75"));
    let error = case_id(&py_test("1Y", "2026-03-02", "2.1"));
    lite.store.record_function_test(&hash, &fail, RUN_FAIL, "fail", DETAIL_FAIL).unwrap();
    lite.store.record_function_test(&hash, &error, RUN_ERROR, "error", DETAIL_ERROR).unwrap();
}

fn plain(h: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in h.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The page's tests section up to its "Each test" list, as plain text.
async fn tests_part(m: &Served) -> String {
    let r = fetch(m, &format!("/fn/{PY}"), &[("accept", "text/html")]).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let h = r.text();
    let start = h.find("<section id=\"tests\">").unwrap_or_else(|| panic!("no tests section: {h}"));
    let end = h[start..].find("<h3>Each test</h3>").map_or(h.len(), |e| start + e);
    plain(&h[start..end])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn f_the_function_page_explains_its_open_counterexamples() {
    let m = served("p062-f-open", two_open).await;
    let t = tests_part(&m).await;
    assert!(t.contains("2 counterexamples"), "the counterexamples line: {t}");
    let low = t.to_lowercase();
    for want in ["a counterexample is", "own test", "fail", "open counterexample", "clears", "republish"] {
        assert!(low.contains(want), "the explanation says {want:?}: {t}");
    }
    let rerun = format!("datumesh-mesh rerun-tests {PY}");
    assert!(t.contains(&rerun), "the operator's command, with the function's name ({rerun}): {t}");
    for (detail, at) in [(DETAIL_FAIL, RUN_FAIL), (DETAIL_ERROR, RUN_ERROR)] {
        assert!(t.contains(detail), "each open one's detail ({detail}): {t}");
        assert!(t.contains(at), "when each was last run ({at}): {t}");
    }

    // the JSON form carries the detail and the last run of each of the mesh's own
    let r = fetch(&m, &format!("/fn/{PY}?format=json"), &[("accept", "application/json")]).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let j = r.json();
    let open = j["tests"]["open_counterexamples"].as_array().unwrap_or_else(|| panic!("{j}")).clone();
    assert_eq!(open.len(), 2, "{j}");
    let by_case = |case: &str| {
        open.iter().find(|o| o["case"] == case).unwrap_or_else(|| panic!("{case} is not listed: {j}")).clone()
    };
    let fail = by_case(&case_id(&py_test("10Y", "2026-03-02", "2.75")));
    assert_eq!(
        (fail["signer"].as_str(), fail["detail"].as_str(), fail["last_run_at"].as_str()),
        (Some(HOST), Some(DETAIL_FAIL), Some(RUN_FAIL)),
        "{fail}"
    );
    let error = by_case(&case_id(&py_test("1Y", "2026-03-02", "2.1")));
    assert_eq!(
        (error["signer"].as_str(), error["detail"].as_str(), error["last_run_at"].as_str()),
        (Some(HOST), Some(DETAIL_ERROR), Some(RUN_ERROR)),
        "{error}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn f_without_counterexamples_there_is_no_explanation() {
    let m = served("p062-f-none", |_| {}).await;
    let t = tests_part(&m).await;
    assert!(t.contains("0 counterexamples"), "{t}");
    let low = t.to_lowercase();
    assert!(!low.contains("a counterexample is"), "no explanation with zero counterexamples: {t}");
    assert!(!low.contains("rerun-tests"), "no explanation with zero counterexamples: {t}");
}
