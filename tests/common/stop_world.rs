//! The world of the `stop` word tests (SPEC 5.5, 5.6, 15.12; provisional; BRIEF-stop.md; written before the source and not
//! compiled here). Included by `#[path]` next to `common/calculus.rs`, as its helpers are used.
//!
//! Names under `scratch_stop`. Stored: `reading(site)` with N = 10 and S = 30, and `flag(line)` with L1 = 0, L2 = 1, L3 = 2,
//! L4 = 1, L5 = 0 (no cell for L0). Worked out:
//!
//! * `gate(site)` = `if reading < 20 then 0 else stop(TEXT_HIGH)`: 0 for N, a stop for S;
//! * `figure(site)` = `reading + gate`: the figure above it, 10 for N, the same stop for S;
//! * `safe(site)` = `otherwise(figure, 7)`: 10 for N, the same stop for S (nothing catches a stop);
//! * `broken(site)`: a division by zero, an ordinary fault to compare with;
//! * `chk(line)` over the ids L0..L5 (an `extent`): 1 for L1 and L5, a stop with TEXT_ONE for L2 and L4, a stop with TEXT_TWO
//!   for L3, and no value for L0 (its `flag` is not there);
//! * `total(scale)` = `sum(chk(line: *)) * scale` and `safe_total(scale)` = `otherwise(sum(chk(line: *)), 7) * scale`;
//! * `plain_chk(line)` = `flag + 1` over the same ids and `plain_total(scale)`: a list of a function that cannot stop, whose
//!   member L0 has no value, so `otherwise` gives 7 (15.12, as before).
#![allow(dead_code)]

use datumesh_http::publish::publish_stored_with;
use datumesh_store::SqliteStore;
use serde_json::{json, Value};

use crate::calculus::{cell_json, core_id, formula_line, reading_sig, site_cell, Reply};
use crate::common::lite::HOST;
use crate::common::pub031::{function_line, opts, write};
use crate::common::readpath::{serve_lite, Served};

pub const STOP_PFX: &str = "mesh-test.datumesh.com/scratch_stop";

pub const TEXT_HIGH: &str = "The reading is too high: ask reading";
pub const TEXT_ONE: &str = "Row one is missing: ask flag";
pub const TEXT_TWO: &str = "Row two is missing: ask flag";

/// After the publish at `NOW` (12:00:00): the feeds' times, and instants between them.
pub const T2: &str = "2026-11-15T12:00:02.000000Z";
pub const T3: &str = "2026-11-15T12:00:03.000000Z";
pub const T4: &str = "2026-11-15T12:00:04.000000Z";
pub const BETWEEN_1_2: &str = "2026-11-15T12:00:01.500000Z";
pub const BETWEEN_3_4: &str = "2026-11-15T12:00:03.500000Z";

const STR: &str = r#"{"type":"string","valid":false}"#;
const NUM: &str = r#"{"type":"number","unit":"1","valid":false}"#;
const RET: &str = r#"{"type":"number","unit":"1"}"#;

/// The full name of a function of the world.
pub fn at(f: &str) -> String {
    format!("{STOP_PFX}/{f}")
}

fn line_sig() -> String {
    format!(r#"{{"args":{{"line":{STR}}},"order":["line"],"returns":{RET}}}"#)
}

fn chk_sig() -> String {
    format!(
        r#"{{"args":{{"line":{{"extent":["L0","L1","L2","L3","L4","L5"],"type":"string","valid":false}}}},"order":["line"],"returns":{RET}}}"#
    )
}

fn scale_sig() -> String {
    format!(r#"{{"args":{{"scale":{NUM}}},"order":["scale"],"returns":{RET}}}"#)
}

fn flag_cell(line: &str, value: &str) -> String {
    crate::calculus::cell_line(&at("flag"), json!({"line": {"type": "string", "value": line}}), value)
}

/// The gate's definition, as the function-test files need it too.
pub fn gate_source() -> String {
    format!("if {}(site: site) < 20 then 0 else stop(\"{TEXT_HIGH}\")", at("reading"))
}

pub fn world_lines() -> Vec<String> {
    let (reading, flag) = (at("reading"), at("flag"));
    vec![
        function_line(&reading, &reading_sig(), None),
        site_cell(&reading, "N", "10"),
        site_cell(&reading, "S", "30"),
        function_line(&flag, &line_sig(), None),
        flag_cell("L1", "0"),
        flag_cell("L2", "1"),
        flag_cell("L3", "2"),
        flag_cell("L4", "1"),
        flag_cell("L5", "0"),
        formula_line(&at("gate"), &gate_source(), &reading_sig(), None),
        formula_line(&at("figure"), &format!("{reading}(site: site) + {}(site: site)", at("gate")), &reading_sig(), None),
        formula_line(&at("safe"), &format!("otherwise({}(site: site), 7)", at("figure")), &reading_sig(), None),
        formula_line(
            &at("broken"),
            &format!("{reading}(site: site) / ({reading}(site: site) - {reading}(site: site))"),
            &reading_sig(),
            None,
        ),
        formula_line(
            &at("chk"),
            &format!(
                "if {flag}(line: line) = 0 then 1 else (if {flag}(line: line) = 1 then stop(\"{TEXT_ONE}\") else stop(\"{TEXT_TWO}\"))"
            ),
            &chk_sig(),
            None,
        ),
        formula_line(&at("total"), &format!("sum({}(line: *)) * scale", at("chk")), &scale_sig(), None),
        formula_line(
            &at("safe_total"),
            &format!("otherwise(sum({}(line: *)), 7) * scale", at("chk")),
            &scale_sig(),
            None,
        ),
        formula_line(&at("plain_chk"), &format!("{flag}(line: line) + 1"), &chk_sig(), None),
        formula_line(
            &at("plain_total"),
            &format!("otherwise(sum({}(line: *)), 7) * scale", at("plain_chk")),
            &scale_sig(),
            None,
        ),
    ]
}

pub async fn world(label: &str) -> Served {
    serve_lite(label, &world_lines(), None, |_| {}).await
}

/// `/cell/<f>?site=<site>`.
pub fn cell_path(f: &str, site: &str) -> String {
    format!("/cell/{}?site={site}", at(f))
}

/// The canonical call of `gate` for `site`, as `resolved.call` writes it.
pub fn gate_call(site: &str) -> String {
    format!(r#"{}(site: "{site}")"#, at("gate"))
}

/// The canonical call of `chk` for `line`.
pub fn chk_call(line: &str) -> String {
    format!(r#"{}(line: "{line}")"#, at("chk"))
}

/// A call as a request text, for `/whatif` and `/x/calc`.
pub fn call_of(f: &str, site: &str) -> String {
    format!(r#"{}(site: "{site}")"#, at(f))
}

pub fn body_text(r: &Reply) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}

/// An envelope that says a formula stopped: `not_covered`, the fault, `stop` exactly `text` and, when given, `cell`; no
/// receipt and no error.
pub fn assert_stop_envelope(v: &Value, text: &str, cell: Option<&str>) {
    assert_eq!(v["outcome"], "not_covered", "{v}");
    assert_eq!(v["fault"], "E_FORMULA_STOP", "{v}");
    let want = match cell {
        Some(c) => json!({"text": text, "cell": c}),
        None => json!({"text": text}),
    };
    assert_eq!(v["stop"], want, "stop is exactly the text and the cell below: {v}");
    assert!(v.get("receipt").is_none() && v.get("error").is_none(), "{v}");
}

/// The same, with the status of the answer (404, as for another fault).
pub fn assert_stop(r: &Reply, text: &str, cell: Option<&str>) {
    assert_eq!(r.status, 404, "{}", body_text(r));
    assert_stop_envelope(&r.json, text, cell);
}

/// The answer through core's `check_answer` for a request for `cell` (a cell object of 4.4) as of `asof`.
pub fn checked(r: &Reply, cell: &Value, asof: Option<&str>) -> datumesh_core::Answer {
    let req = datumesh_core::Request::new(&core_id(cell), asof).unwrap();
    datumesh_core::check_answer(r.status, &r.body, &datumesh_core::Keys::new(), &req)
        .unwrap_or_else(|e| panic!("check_answer: {e}: {}", body_text(r)))
}

/// What core says of a stop answer: the fault and the text and cell of `stop`.
pub fn assert_core_stop(a: &datumesh_core::Answer, text: &str, cell: Option<&str>) {
    assert_eq!(a.fault, Some(datumesh_core::Fault::Stop));
    let s = a.stop.as_ref().expect("core reads the member stop");
    assert_eq!(s.text, text);
    assert_eq!(s.cell.as_deref(), cell);
}

/// A cell object of the world, for `check_answer` and overrides.
pub fn cell_of(m: &Served, f: &str, arg: &str, value: &str) -> Value {
    cell_json(m, &at(f), &[(arg, "string", value)])
}

/// Status and headers of a GET.
pub async fn raw(m: &Served, path: &str) -> (u16, reqwest::header::HeaderMap, Vec<u8>) {
    let r = m.http.get(format!("{}{path}", m.base)).send().await.unwrap();
    (r.status().as_u16(), r.headers().clone(), r.bytes().await.unwrap().to_vec())
}

/// What a feed process does: a handle of its own on the store file, the lines published at `when`.
pub fn feed(m: &Served, lines: &[String], when: &'static str) {
    let f = write(&m.lite, &format!("feed-{when}.jsonl"), lines);
    let store = SqliteStore::open(m.lite.path("store.db")).unwrap();
    publish_stored_with(&store, &m.lite.key, HOST, &[HOST.to_string()], &f, &opts(when))
        .unwrap_or_else(|e| panic!("feed refused: {e}"));
}
