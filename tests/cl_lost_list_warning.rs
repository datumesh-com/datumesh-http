//! The lost-list warning at publish (the implementer's request of 25 Dec, group C; DESIGN-object-lists-and-slices.md 4.7,
//! "The list method defined again": its old cells belong to the old hash, so the list is empty until they are recorded
//! again, and a sum is 0). A class bound again whose `extent.objects_from` method has a NEW function hash and no cells, while the
//! old function has some, gives ONE warning naming the class, the method and both hashes; the class IS bound (a warning, never
//! a refusal). `Published::warnings` (provisional): a `Vec<String>`, empty when there is none. Local's `Defined::warnings` is
//! `datumesh-local-over`'s to test.
//!
//! No warning when: the first definition; the same hash; the same file carries cells for the new function; the old one had
//! none; the old one's only cell was withdrawn; an unchanged file is published again. (Only the http side here.)

mod common;
#[path = "common/crworld.rs"]
mod crworld;

use common::lite::*;
use common::pub031::snapshot;
use crworld::*;
use datumesh_store::Store;
use serde_json::{json, Value};

const C: &str = "mesh-test.datumesh.com/shop/wl";
const T0: &str = "2026-11-15T11:59:59.000000Z";
const T1: &str = "2026-11-15T12:00:01.000000Z";
const T2: &str = "2026-11-15T12:00:02.000000Z";
const T3: &str = "2026-11-15T12:00:03.000000Z";

fn class_host() -> String {
    format!("{HOST}/shop/wl")
}

fn sig(unit: &str) -> Value {
    json!({"args": {"k": {"type": "string", "valid": false}}, "order": ["k"], "returns": {"type": "number", "unit": unit}})
}

fn class_text(unit: &str, extra_methods: Value) -> String {
    let mut methods = json!({"net": {"stored": sig(unit)}});
    for (k, v) in extra_methods.as_object().unwrap() {
        methods[k] = v.clone();
    }
    json!({"class": class_host(), "descriptor": {
        "keys": {"k": {"key_normalisation": "none", "type": "string"}},
        "methods": methods,
        "order": ["k"],
        "extent": {"objects_from": ["net"]},
        "steward": {"namespace": HOST, "process": format!("https://{HOST}/classes/change")}}})
    .to_string()
}

fn net_cell(k: &str, unit_value: &str) -> String {
    cell_line(&format!("{}/net", class_host()), &[("k", "string", k)], ("number", unit_value))
}

fn warnings_of(p: &datumesh_http::publish::Published) -> Vec<String> {
    p.warnings.iter().map(|w| w.to_string()).collect()
}

/// The first definition and a world with cells: no warning.
fn first(lite: &Lite) {
    let p = publish(lite, "wl1.jsonl", &[class_text("1", json!({})), net_cell("a", "1"), net_cell("b", "2")], T0)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings_of(&p).is_empty(), "the first definition warns about nothing: {:?}", warnings_of(&p));
}

#[test]
fn the_class_with_a_new_list_method_and_no_cells_is_bound_with_one_warning() {
    let lite = Lite::new("wl-main");
    first(&lite);
    let old = fn_hash(&lite, &format!("{}/net", class_host()));
    let old_class = class_hash(&lite, &class_host());
    let p = publish(&lite, "wl2.jsonl", &[class_text("EUR", json!({}))], T1)
        .unwrap_or_else(|e| panic!("a warning, never a refusal: {e}"));
    let new = fn_hash(&lite, &format!("{}/net", class_host()));
    assert_ne!(old, new);
    assert_ne!(class_hash(&lite, &class_host()), old_class, "the class IS bound, to the new descriptor");
    let w = warnings_of(&p);
    assert_eq!(w.len(), 1, "{w:?}");
    for part in [class_host().as_str(), "net", old.as_str(), new.as_str()] {
        assert!(w[0].contains(part), "the warning names {part}: {}", w[0]);
    }
    assert!(lite.store.resolve_class_binding(&class_host(), END).unwrap().is_some());
}

#[test]
fn no_warning_for_the_first_definition_the_same_hash_or_an_unchanged_file() {
    let lite = Lite::new("wl-quiet");
    first(&lite);
    // the same list method (same hash), another method added: bound again, no warning
    let p = publish(&lite, "wl2.jsonl", &[class_text("1", json!({"extra": {"stored": sig("1")}}))], T1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings_of(&p).is_empty(), "{:?}", warnings_of(&p));
    // an unchanged file published again
    let before = snapshot(&lite);
    let p = publish(&lite, "wl2.jsonl", &[class_text("1", json!({"extra": {"stored": sig("1")}}))], T1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings_of(&p).is_empty(), "{:?}", warnings_of(&p));
    assert_eq!(snapshot(&lite), before);
}

#[test]
fn no_warning_when_the_same_file_carries_cells_for_the_new_function() {
    let lite = Lite::new("wl-cells");
    first(&lite);
    let p = publish(&lite, "wl2.jsonl", &[class_text("EUR", json!({})), net_cell("a", "5")], T1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings_of(&p).is_empty(), "{:?}", warnings_of(&p));
}

#[test]
fn no_warning_when_the_old_function_had_no_cells() {
    let lite = Lite::new("wl-oldempty");
    publish(&lite, "wl1.jsonl", &[class_text("1", json!({}))], T0).unwrap_or_else(|e| panic!("{e}"));
    let p = publish(&lite, "wl2.jsonl", &[class_text("EUR", json!({}))], T1).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings_of(&p).is_empty(), "{:?}", warnings_of(&p));
}

#[test]
fn no_warning_when_the_olds_only_cell_was_withdrawn() {
    let lite = Lite::new("wl-withdrawn");
    publish(&lite, "wl1.jsonl", &[class_text("1", json!({})), net_cell("a", "1")], T0)
        .unwrap_or_else(|e| panic!("{e}"));
    publish(
        &lite,
        "wl2.jsonl",
        &[withdrawal_line(&format!("{}/net", class_host()), &[("k", "string", "a")], "gone")],
        T1,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let p = publish(&lite, "wl3.jsonl", &[class_text("EUR", json!({}))], T2).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings_of(&p).is_empty(), "{:?}", warnings_of(&p));
    let _ = T3;
    let _ = C;
}
