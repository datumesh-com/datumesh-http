//! A value is of its function's type (SPEC 8.1, the last paragraph; provisional, the class layer; REPORT-a-value-of-the-
//! wrong-type-and-a-closed-list.md part 1). A mesh MUST NOT record, import or serve as its own a stored value whose `type`
//! is not the declared return type of its function: it refuses it with `E_RETURN_TYPE`, naming the cell, the declared
//! type and the one given. Where the return declares `classes`, the value is the key encoding (16.5) of an object of one of
//! them; anything else is `E_KEY_ENCODING`; that the object exists is not checked. A withdrawal has no type and passes. An
//! evaluator that meets a stored value of the wrong type already in the store does not evaluate with it.
//!
//! The world: `vt/level(site) -> number` (recorded), `vt/word(site) -> string`, `vt/owner(row) -> a key of class
//! vt/acct`, classes `vt/acct` and `vt/other` (one text key `code` each), and the formula `vt/double(site) = level * 2`.
//!
//! What is tested, and the names that are mine (provisional): the refusal is the whole file (the store is byte for byte
//! what it was, `refused_whole`), at the line of the cell, the message holds the code, the cell's function name, the
//! declared and the given type (and, for a link, `E_KEY_ENCODING` and the class). Ways in: `publish` JSONL cell lines (the
//! lines of a class file are the same lines), `import_signed`, `POST /bundles`. NOT written here, said plainly: the feeds
//! (whether they share the publish path is the implementer's to say; add the same case when they do) and a receipt fetched
//! from another mesh by the mesh itself (the cross-mesh fixtures of `cross_mesh.rs` are heavier than this file; the local
//! side's `value_types_local.rs` covers a foreign receipt).

#[path = "common/calculus.rs"]
mod calculus;
mod common;
#[path = "common/publish4.rs"]
mod publish4;

use common::lite::*;
use common::pub031::{class_line, function_line, refused_whole, run, snapshot, write};
use common::readpath::build_served;
use common::world::class_json;
use common::*;
use datumesh_core::{Cell, ReceiptBuilder};
use datumesh_http::bundle;
use datumesh_store::Store;
use publish4::{public, stored_fn};
use serde_json::{json, Value};

const NS: &str = "mesh-test.datumesh.com/vt";
const LEVEL: &str = "mesh-test.datumesh.com/vt/level";
const WORD: &str = "mesh-test.datumesh.com/vt/word";
const OWNER: &str = "mesh-test.datumesh.com/vt/owner";
const DOUBLE: &str = "mesh-test.datumesh.com/vt/double";
const ACCT: &str = "mesh-test.datumesh.com/vt/acct";
const OTHER: &str = "mesh-test.datumesh.com/vt/other";
const T1: &str = "2026-11-15T12:00:01.000000Z";
const T2: &str = "2026-11-15T12:00:02.000000Z";

const STR: &str = r#"{"type":"string","valid":false}"#;

fn sig(returns: &str) -> String {
    format!(r#"{{"args":{{"site":{STR}}},"order":["site"],"returns":{returns}}}"#)
}

fn owner_sig() -> String {
    format!(r#"{{"args":{{"row":{STR}}},"order":["row"],"returns":{{"classes":["{ACCT}"],"type":"string"}}}}"#)
}

fn label_sig() -> String {
    format!(r#"{{"args":{{"code":{STR}}},"order":["code"],"returns":"string"}}"#)
}

fn cell(f: &str, arg: &str, key: &str, value: Value) -> String {
    json!({"cell": {"fn": f, "args": {arg: {"type": "string", "value": key}}}, "licence": "CC0-1.0",
        "summary": "Synthetic test data.", "value": value, "tx": T1, "asof": T1})
    .to_string()
}

fn num(v: &str) -> Value {
    json!({"type": "number", "value": v})
}

fn text(v: &str) -> Value {
    json!({"type": "string", "value": v})
}

/// A store with the functions, the two classes (bound), and nothing recorded.
fn world(label: &str) -> Lite {
    let lite = Lite::new(label);
    let f = write(
        &lite,
        "functions.jsonl",
        &[
            function_line(LEVEL, &sig(r#"{"type":"number","unit":"GBP"}"#), None),
            function_line(WORD, &sig(r#""string""#), None),
            function_line(OWNER, &owner_sig(), None),
            function_line(&format!("{ACCT}/label"), &label_sig(), None),
            function_line(&format!("{OTHER}/label"), &label_sig(), None),
            json!({"formula": DOUBLE, "source": format!("{LEVEL}(site: site) * 2"),
                   "signature": serde_json::from_str::<Value>(&sig(r#"{"type":"number","unit":"GBP"}"#)).unwrap()})
            .to_string(),
        ],
    );
    run(&lite, &f, NOW).unwrap_or_else(|e| panic!("functions: {e}"));
    let hash = |n: &str| lite.store.resolve_binding(n, END).unwrap().unwrap().fn_hash;
    let keys = r#"{"code":{"key_normalisation":"none","type":"string"}}"#;
    let c = write(
        &lite,
        "classes.jsonl",
        &[
            class_line(
                ACCT,
                &class_json(keys, &["code"], &[("label", &hash(&format!("{ACCT}/label")))], HOST, ""),
                None,
            ),
            class_line(
                OTHER,
                &class_json(keys, &["code"], &[("label", &hash(&format!("{OTHER}/label")))], HOST, ""),
                None,
            ),
        ],
    );
    run(&lite, &c, NOW).unwrap_or_else(|e| panic!("classes: {e}"));
    lite
}

/// The refusal of a file of one cell line: at line 1, nothing written, the message with the code and what the rule names.
fn refused(label: &str, line: String, code: &str, names: &[&str]) {
    let lite = world(label);
    let e = refused_whole(&lite, "bad.jsonl", std::slice::from_ref(&line), 1, T1);
    for n in std::iter::once(code).chain(names.iter().copied()) {
        assert!(e.detail.contains(n), "the message names {n}: {} (line: {line})", e.detail);
    }
}

fn accepted(label: &str, line: String) {
    let lite = world(label);
    let f = write(&lite, "ok.jsonl", std::slice::from_ref(&line));
    run(&lite, &f, T1).unwrap_or_else(|e| panic!("{line}: {e}"));
}

// ---- publish: the type of a value -----------------------------------------------------------------------------------------

#[test]
fn a_string_for_a_number_is_refused_naming_the_cell_and_both_types() {
    refused("vt-1", cell(LEVEL, "site", "a", text("oops")), "E_RETURN_TYPE", &["level", "number", "string"]);
}

#[test]
fn a_number_for_a_word_and_a_boolean_for_a_word_are_refused() {
    refused("vt-2", cell(WORD, "site", "a", num("1")), "E_RETURN_TYPE", &["word", "string", "number"]);
    refused(
        "vt-3",
        cell(WORD, "site", "a", json!({"type": "boolean", "value": true})),
        "E_RETURN_TYPE",
        &["word", "string", "boolean"],
    );
}

#[test]
fn the_declared_type_is_accepted() {
    accepted("vt-4", cell(LEVEL, "site", "a", num("5")));
    accepted("vt-5", cell(WORD, "site", "a", text("vat_control")));
}

/// A file with one wrong cell among right ones is refused whole, at that cell's line, and writes nothing.
#[test]
fn one_wrong_cell_refuses_the_whole_file_at_its_line() {
    let lite = world("vt-6");
    let lines = [
        cell(LEVEL, "site", "a", num("1")),
        cell(LEVEL, "site", "b", num("2")),
        cell(LEVEL, "site", "c", text("three")),
        cell(LEVEL, "site", "d", num("4")),
    ];
    let e = refused_whole(&lite, "mixed.jsonl", &lines, 3, T1);
    assert!(e.detail.contains("E_RETURN_TYPE") && e.detail.contains("level"), "{}", e.detail);
}

/// A class method's cell (the cells of a class file are the same lines) with a number for its string is refused whole.
#[test]
fn a_class_methods_cell_with_a_wrong_value_is_refused_whole() {
    let lite = world("vt-7");
    let lines = [
        cell(&format!("{ACCT}/label"), "code", "a1", text("fine")),
        cell(&format!("{ACCT}/label"), "code", "a2", num("7")),
    ];
    let e = refused_whole(&lite, "class.jsonl", &lines, 2, T1);
    assert!(e.detail.contains("E_RETURN_TYPE") && e.detail.contains("label"), "{}", e.detail);
}

/// A withdrawal has no value and no type: it passes.
#[test]
fn a_withdrawal_passes() {
    let lite = world("vt-8");
    let f = write(&lite, "a.jsonl", &[cell(LEVEL, "site", "a", num("1"))]);
    run(&lite, &f, T1).unwrap();
    let w = json!({"cell": {"fn": LEVEL, "args": {"site": {"type": "string", "value": "a"}}}, "licence": "CC0-1.0",
        "summary": "Synthetic test data.", "withdrawn": "gone", "tx": T2, "asof": T2})
    .to_string();
    let f = write(&lite, "w.jsonl", &[w]);
    run(&lite, &f, T2).unwrap_or_else(|e| panic!("a withdrawal is refused: {e}"));
}

// ---- links ----------------------------------------------------------------------------------------------------------------

fn key_of(class: &str, code: &str) -> String {
    format!(r#"{class}(code:"{code}")"#)
}

#[test]
fn a_link_that_is_a_key_of_a_declared_class_is_accepted_and_the_object_need_not_exist() {
    accepted("vt-9", cell(OWNER, "row", "r1", text(&key_of(ACCT, "a1"))));
    accepted("vt-10", cell(OWNER, "row", "r1", text(&key_of(ACCT, "nobody-recorded-this"))));
}

#[test]
fn a_link_that_is_not_a_key_is_e_key_encoding() {
    refused("vt-11", cell(OWNER, "row", "r1", text("a1")), "E_KEY_ENCODING", &["owner"]);
    refused("vt-12", cell(OWNER, "row", "r1", text("not a key(")), "E_KEY_ENCODING", &["owner"]);
}

#[test]
fn a_key_of_another_class_is_e_key_encoding_too() {
    refused("vt-13", cell(OWNER, "row", "r1", text(&key_of(OTHER, "a1"))), "E_KEY_ENCODING", &["owner"]);
}

#[test]
fn a_number_for_a_link_is_the_wrong_type() {
    refused("vt-14", cell(OWNER, "row", "r1", num("1")), "E_RETURN_TYPE", &["owner", "string", "number"]);
}

// ---- import_signed and POST /bundles ------------------------------------------------------------------------------------------

fn wrong_receipt(host: &str, site: &str, value: datumesh_core::Scalar) -> Vec<u8> {
    let ns = publish4::ns_of(host);
    let cell =
        Cell { ns: ns.clone(), fn_name: "level".into(), fn_hash: stored_fn().hash(), args: args(&[("site", s(site))]) };
    let r = ReceiptBuilder::new()
        .cell(cell)
        .value(value)
        .valid(args(&[]))
        .asof(publish4::TX)
        .tx(publish4::TX)
        .issued(publish4::TX)
        .publisher(&ns)
        .signer_host(host)
        .licence("CC0-1.0")
        .summary("test")
        .sign(&key_for(host))
        .unwrap();
    receipt_json(&r)
}

fn bundle_of(host: &str, receipts: Vec<Vec<u8>>) -> Vec<u8> {
    publish4::simple_bundle_with(host, &seed_for(host), receipts, None)
}

/// `stored_fn` returns a number: a bundle whose receipt carries a string is refused by `import_signed`, nothing written.
#[test]
fn import_signed_refuses_a_receipt_of_the_wrong_type_and_writes_nothing() {
    let lite = Lite::new("vt-import");
    let b = bundle_of(HOST, vec![wrong_receipt(HOST, "N", s("oops"))]);
    let before = snapshot(&lite);
    let owned: Vec<String> = Vec::new();
    let e = bundle::import_signed(&*lite.store, HOST, &owned, &FixedClock(NOW), &b).expect_err("refused");
    let text = e.to_string();
    assert!(text.contains("E_RETURN_TYPE"), "{text}");
    assert!(text.contains("number") && text.contains("string"), "declared and given: {text}");
    assert_eq!(snapshot(&lite), before, "nothing written");
    // the right type imports
    let ok = bundle_of(HOST, vec![wrong_receipt(HOST, "N", n("42"))]);
    bundle::import_signed(&*lite.store, HOST, &owned, &FixedClock(NOW), &ok).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn post_bundles_refuses_a_receipt_of_the_wrong_type_and_serves_nothing() {
    let p = public("vt-post", &[], None).await;
    let r = p.post(bundle_of(HOST, vec![wrong_receipt(HOST, "N", s("oops"))])).await;
    assert!((400..=422).contains(&r.status), "{}: {}", r.status, r.text());
    assert!(r.text().contains("E_RETURN_TYPE"), "{}", r.text());
    let c = p.get(&publish4::level_cell_path(HOST, "N"), &[]).await;
    assert_ne!(c.status, 200, "nothing is served: {}", c.text());
    let ok = p.post(bundle_of(HOST, vec![wrong_receipt(HOST, "N", n("42"))])).await;
    assert_eq!(ok.status, 201, "{}", ok.text());
}

// ---- a wrong value already in the store ---------------------------------------------------------------------------------------

/// Put there directly (a value recorded before the rule): a computed figure that reads it does not evaluate with it. It is
/// not `ok` with a value, at `/cell`, in a slice read, or in a calc; the answer carries `E_RETURN_TYPE`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wrong_value_already_in_the_store_is_not_served_inside_a_computed_figure() {
    let lite = world("vt-old");
    let hash = lite.store.resolve_binding(LEVEL, END).unwrap().unwrap().fn_hash;
    let put = |site: &str, value: datumesh_core::Scalar| {
        let cell =
            Cell { ns: NS.into(), fn_name: "level".into(), fn_hash: hash.clone(), args: args(&[("site", s(site))]) };
        let r = ReceiptBuilder::new()
            .cell(cell.clone())
            .value(value)
            .valid(Default::default())
            .asof(T1)
            .tx(T1)
            .issued(T1)
            .publisher(HOST)
            .signer_host(HOST)
            .licence("CC0-1.0")
            .summary("Synthetic test data.")
            .sign(&lite.key)
            .unwrap();
        let h = lite.store.put_receipt(&receipt_json(&r)).unwrap();
        lite.store.put_version(&cell.id(), T1, &h).unwrap();
    };
    put("good", n("5"));
    put("bad", s("oops"));
    let w = build_served(lite, None, |_| {}).await;
    let ok = w.get(&format!("/cell/{DOUBLE}?site=good")).await;
    assert_eq!((ok["outcome"].as_str(), ok["receipt"]["value"].as_str()), (Some("ok"), Some("10")), "{ok}");
    let (status, body) = w.raw(&format!("/cell/{DOUBLE}?site=bad")).await;
    let text = String::from_utf8_lossy(&body).into_owned();
    assert_ne!(status, 200, "{text}");
    assert!(text.contains("E_RETURN_TYPE"), "{text}");
    assert!(!text.contains("oops") || text.contains("E_RETURN_TYPE"), "{text}");
    // a calc over the slice that holds it
    let r = w
        .http
        .post(format!("{}/x/calc", w.base))
        .header("content-type", "application/json")
        .body(json!({"formula": format!("sum({LEVEL}(site: *))")}).to_string())
        .send()
        .await
        .unwrap();
    let status = r.status().as_u16();
    let body = String::from_utf8_lossy(&r.bytes().await.unwrap()).into_owned();
    assert_ne!(status, 200, "{body}");
    assert!(body.contains("E_RETURN_TYPE"), "{body}");
}
