//! Rows of one's own under the licence word `private` (BRIEF-private-licence.md, note 31-02): the mesh's publish
//! refuses a cell line, a row or a withdrawal, under that word when the signing host is rooted, that is, not under
//! `.invalid`, so that a web mesh never holds such a row and has nothing to serve. The refusal names the line, the code
//! `E_LICENCE_NOT_PUBLISHABLE` and the word, and nothing of the file is written. A host under `.invalid` signs it as
//! before. Written before the refusal exists: the tests of the refusal fail on the released publish, which signs the
//! row. Offline, on SQLite stores and the fixed clock of the 1.8b tests.

mod common;

use std::path::Path;

use common::lite::*;
use common::pub031::{function_line, opts, rate_sig_plain, refused_whole, run, snapshot, unbound, write, T2};
use datumesh_http::publish::{publish_stored_with, PublishError, Published};
use serde_json::json;

const CODE: &str = "E_LICENCE_NOT_PUBLISHABLE";
const PRIVATE: &str = "private";
const OPEN: &str = "CC0-1.0";
/// A restricted licence that is not the one word: the mesh does not look at it, as released.
const OTHER: &str = "https://example.org/terms";
const LEVEL: &str = "mesh-test.datumesh.com/scratch_private/level";
const UNROOTED: &str = "local.invalid";
const LOCAL_LEVEL: &str = "local.invalid/scratch_private/level";

/// A cell line of the `level` function (the arguments of `rate_sig_plain`) for `date`, under `licence`; no `tx` or
/// `asof`, so the run's clock gives both.
fn cell(function: &str, date: &str, licence: &str) -> String {
    json!({
        "cell": {"fn": function, "args": {
            "base": {"type": "string", "value": "EUR"},
            "date": {"type": "date", "value": date},
            "quote": {"type": "string", "value": "USD"}
        }},
        "licence": licence,
        "summary": "A level.",
        "value": {"type": "number", "value": "1"}
    })
    .to_string()
}

/// The withdrawal of the same cell, under `licence`.
fn withdrawal(function: &str, date: &str, licence: &str) -> String {
    let mut v: serde_json::Value = serde_json::from_str(&cell(function, date, licence)).unwrap();
    v.as_object_mut().unwrap().remove("value");
    v["withdrawn"] = json!("closed");
    v.to_string()
}

fn function(name: &str) -> String {
    function_line(name, &rate_sig_plain(), None)
}

/// A store whose namespace is the unrooted host (its key document held, as the mesh's own is).
fn unrooted(label: &str) -> Lite {
    let lite = Lite::new(label);
    let doc = datumesh_http::keydoc::with_key(UNROOTED, None, &lite.key, K_FROM).unwrap();
    datumesh_store::Store::put_namespace(&*lite.store, UNROOTED, &doc, K_FROM).unwrap();
    lite
}

fn run_local(lite: &Lite, path: &Path, now: &'static str) -> Result<Published, PublishError> {
    let owned = vec![UNROOTED.to_string()];
    publish_stored_with(&*lite.store, &lite.key, UNROOTED, &owned, path, &opts(now))
}

/// The refusal says the code and the word; its text names the line.
fn says_private(e: &PublishError, line: usize) {
    assert_eq!(e.line, line, "{e}");
    assert!(e.detail.contains(CODE), "the code: {e}");
    assert!(e.detail.contains(&format!("{CODE} {PRIVATE}")), "the word, as the licence: {e}");
    assert!(e.to_string().contains(&format!("line {line}")), "the line: {e}");
}

#[test]
fn a_private_row_for_a_rooted_host_is_refused_and_nothing_is_written() {
    let lite = Lite::new("pr-http-1");
    let lines = [function(LEVEL), cell(LEVEL, "2026-03-02", PRIVATE)];
    let e = refused_whole(&lite, "f.jsonl", &lines, 2, NOW);
    says_private(&e, 2);
    assert!(unbound(&lite, LEVEL), "not even the function line is kept");
}

#[test]
fn a_private_row_after_open_ones_refuses_the_whole_file() {
    let lite = Lite::new("pr-http-2");
    let lines = [
        function(LEVEL),
        cell(LEVEL, "2026-03-02", OPEN),
        cell(LEVEL, "2026-03-03", OPEN),
        cell(LEVEL, "2026-03-04", PRIVATE),
    ];
    let e = refused_whole(&lite, "f.jsonl", &lines, 4, NOW);
    says_private(&e, 4);
    assert!(unbound(&lite, LEVEL), "the open lines before it are not kept");
}

#[test]
fn a_private_row_first_among_open_ones_names_its_own_line() {
    let lite = Lite::new("pr-http-3");
    let lines = [function(LEVEL), cell(LEVEL, "2026-03-02", PRIVATE), cell(LEVEL, "2026-03-03", OPEN)];
    let e = refused_whole(&lite, "f.jsonl", &lines, 2, NOW);
    says_private(&e, 2);
}

#[test]
fn a_private_withdrawal_for_a_rooted_host_is_refused_and_nothing_is_written() {
    let lite = Lite::new("pr-http-4");
    // The cell is held, open, from the first run.
    let first = write(&lite, "a.jsonl", &[function(LEVEL), cell(LEVEL, "2026-03-02", OPEN)]);
    run(&lite, &first, NOW).unwrap();
    let lines = [withdrawal(LEVEL, "2026-03-02", PRIVATE)];
    let e = refused_whole(&lite, "b.jsonl", &lines, 1, T2);
    says_private(&e, 1);
    // A private withdrawal after open lines of a file: the line of the withdrawal.
    let lines = [cell(LEVEL, "2026-03-05", OPEN), withdrawal(LEVEL, "2026-03-02", PRIVATE)];
    let e = refused_whole(&lite, "c.jsonl", &lines, 2, T2);
    says_private(&e, 2);
}

#[test]
fn the_same_file_under_an_open_licence_publishes_for_the_rooted_host() {
    let lite = Lite::new("pr-http-5");
    let lines = [
        function(LEVEL),
        cell(LEVEL, "2026-03-02", OPEN),
        cell(LEVEL, "2026-03-03", OPEN),
        cell(LEVEL, "2026-03-04", OPEN),
    ];
    let f = write(&lite, "f.jsonl", &lines);
    let before = snapshot(&lite);
    let p = run(&lite, &f, NOW).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((p.functions, p.cells, p.versions), (1, 3, 3), "{p:?}");
    assert_ne!(snapshot(&lite), before);
    assert!(!unbound(&lite, LEVEL));
    // And its withdrawal, later.
    let w = write(&lite, "w.jsonl", &[withdrawal(LEVEL, "2026-03-02", OPEN)]);
    let p = run(&lite, &w, T2).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(p.versions, 1, "{p:?}");
}

#[test]
fn another_restricted_licence_still_publishes_for_the_rooted_host_as_released() {
    let lite = Lite::new("pr-http-6");
    let f = write(&lite, "f.jsonl", &[function(LEVEL), cell(LEVEL, "2026-03-02", OTHER)]);
    let p = run(&lite, &f, NOW).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((p.cells, p.versions), (1, 1), "{p:?}");
}

#[test]
fn a_private_row_is_signed_for_a_host_under_invalid() {
    let lite = unrooted("pr-http-7");
    let lines =
        [function(LOCAL_LEVEL), cell(LOCAL_LEVEL, "2026-03-02", PRIVATE), cell(LOCAL_LEVEL, "2026-03-03", OPEN)];
    let f = write(&lite, "f.jsonl", &lines);
    let before = snapshot(&lite);
    let p = run_local(&lite, &f, NOW).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((p.functions, p.cells, p.versions), (1, 2, 2), "{p:?}");
    assert_ne!(snapshot(&lite), before, "recorded");
    assert!(!unbound(&lite, LOCAL_LEVEL));
}

#[test]
fn a_private_withdrawal_is_signed_for_a_host_under_invalid() {
    let lite = unrooted("pr-http-8");
    let first = write(&lite, "a.jsonl", &[function(LOCAL_LEVEL), cell(LOCAL_LEVEL, "2026-03-02", PRIVATE)]);
    run_local(&lite, &first, NOW).unwrap_or_else(|e| panic!("{e}"));
    let w = write(&lite, "b.jsonl", &[withdrawal(LOCAL_LEVEL, "2026-03-02", PRIVATE)]);
    let p = run_local(&lite, &w, T2).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(p.versions, 1, "{p:?}");
}
