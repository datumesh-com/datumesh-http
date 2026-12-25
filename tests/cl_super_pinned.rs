//! (c) of the header of `cl_calc_over_class.rs`: the parent's method bound again to another function AFTER the subclass was
//! defined. `super` stays pinned to the function of the subclass's definition (SPEC 16.3), in `/x/calc`, in a definition's
//! own tests and in a plain read of the subclass's cell alike: all three give the same figure (the double of the first
//! function's cell). Written before the source was compiled; tests unreleased.
//! P (stored `moves`: 10, 20, 30, 40, 50 on 1 to 5 January for `a`); S (`moves` = `super.moves(day) * 2`), defined at T_B; at a
//! later clock `P/moves` is bound to another function (another unit). Day 2: 20 doubled is 40.

mod common;
#[path = "common/crworld.rs"]
mod crworld;

use common::lite::*;
use common::pub031::{function_line, opts, write};
use common::readpath::*;
use crworld::*;
use datumesh_http::publish::{publish_stored_checked, PublishError, Published};
use serde_json::{json, Value};

fn shop(name: &str) -> String {
    format!("{HOST}/shop/{name}")
}
fn day_sig(unit: &str) -> Value {
    json!({"args": {"account": {"type": "string", "valid": false}, "day": {"type": "date", "valid": false}},
           "order": ["account", "day"], "returns": {"type": "number", "unit": unit}})
}
fn class_line(name: &str, parent: Option<&str>, methods: Value) -> String {
    let mut d = json!({"methods": methods, "steward": {"namespace": HOST, "process": format!("https://{HOST}/classes/change")}});
    match parent {
        None => {
            d["keys"] = json!({"account": {"key_normalisation": "none", "type": "string"}});
            d["order"] = json!(["account"]);
        }
        Some(p) => {
            d["keys"] = json!({});
            d["order"] = json!([]);
            d["parent"] = json!(p);
        }
    }
    json!({"class": name, "descriptor": d}).to_string()
}

const T_A: &str = "2026-11-15T11:59:59.000000Z";
const T_B: &str = "2026-11-15T12:00:02.000000Z";
const T_C: &str = "2026-11-15T12:00:04.000000Z";
const DAYS: [&str; 5] = ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04", "2026-01-05"];

fn s_line(s: &str, ph: &str) -> String {
    class_line(s, Some(ph), json!({"moves": {"formula": "super.moves(day) * 2", "signature": day_sig("1")}}))
}

/// P with its cells, S defined, and then `P/moves` bound to another function.
fn world(lite: &Lite) -> (String, String, String) {
    let (p, s) = (shop("pp"), shop("ss"));
    let mut first = vec![class_line(&p, None, json!({"moves": {"stored": day_sig("1")}}))];
    for (d, v) in DAYS.iter().zip(["10", "20", "30", "40", "50"]) {
        first.push(cell_line(&format!("{p}/moves"), &[("account", "string", "a"), ("day", "date", d)], ("number", v)));
    }
    publish(lite, "pp.jsonl", &first, T_A).unwrap_or_else(|e| panic!("{e}"));
    let ph = class_hash(lite, &p);
    publish(lite, "ss.jsonl", &[s_line(&s, &ph)], T_B).unwrap_or_else(|e| panic!("{e}"));
    let other = serde_json::to_string(&day_sig("EUR")).unwrap();
    publish(lite, "rebind.jsonl", &[function_line(&format!("{p}/moves"), &other, None)], T_C)
        .unwrap_or_else(|e| panic!("binding the parent's method name again: {e}"));
    (p, s, ph)
}

fn checked(lite: &Lite, lines: &[String], clock: &'static str) -> Result<Published, PublishError> {
    let f = write(lite, "checked.jsonl", lines);
    publish_stored_checked(&*lite.store, &lite.key, HOST, &[HOST.to_string()], &f, &opts(clock))
}

/// `/x/calc` and a plain read of the subclass's cell: the same figure, 40.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calc_and_a_plain_read_keep_the_pin() {
    let lite = Lite::new("csp-calc");
    let (_p, s, _ph) = world(&lite);
    let m = build_served(lite, None, |_| {}).await;
    let r = m
        .http
        .post(format!("{}/x/calc", m.base))
        .json(&json!({"formula": format!(r#"{s}/moves(account: "a", day: 2026-01-02)"#)}))
        .send()
        .await
        .unwrap();
    let st = r.status().as_u16();
    let v: Value = serde_json::from_slice(&r.bytes().await.unwrap()).unwrap_or(Value::Null);
    let val = match &v["value"] {
        Value::String(x) => x.clone(),
        other => other.to_string(),
    };
    assert_eq!((st, val.as_str()), (200, "40"), "/x/calc after the rebinding: {v}");
    let a = ask(&m, &format!("/cell/{s}/moves?account=a&day=2026-01-02")).await;
    assert_eq!((a.outcome(), a.value()), ("ok", Some("40")), "a plain read after the rebinding: {}", a.text);
}

/// A definition's own tests: the same figure. The class line of S is in the same file as the test lines (test lines ALONE for a
/// computed function that is bound already are not run and not kept: released behaviour), the same text and the same `ph` as in
/// `world`. By the code that does NOT pin to the new function: `super` is read from the parent CLASS by its hash `ph`, whose
/// `moves` is the first function; so the class hash of S is the same and nothing is bound again (`functions` and `classes` of
/// `Published` are 0). A test whose `inputs` give the parent's cell 7 expects 14 and passes; 15 is an `Err` naming S/moves.
#[test]
fn a_definitions_tests_keep_the_pin() {
    let lite = Lite::new("csp-tests");
    let (p, s, ph) = world(&lite);
    let before = class_hash(&lite, &s);
    let test = |s: &str, expect: &str| {
        json!({"test": format!("{s}/moves"), "call": format!(r#"{s}/moves(account: "a", day: 2026-01-02)"#),
               "inputs": {format!(r#"{p}/moves(account: "a", day: 2026-01-02)"#): {"type": "number", "value": "7"}},
               "expect": {"type": "number", "value": expect}})
        .to_string()
    };
    let absent = |s: &str| {
        json!({"test": format!("{s}/moves"), "call": format!(r#"{s}/moves(account: "zz", day: 2026-01-02)"#),
               "expect": {"fault": "E_FORMULA_ABSENT"}})
        .to_string()
    };
    let later = "2026-11-15T12:00:05.000000Z";
    let published = checked(&lite, &[s_line(&s, &ph), test(&s, "14"), absent(&s)], later)
        .unwrap_or_else(|e| panic!("the pin gives 7 doubled, 14: {e}"));
    assert_eq!((published.functions, published.classes), (0, 0), "nothing is bound again: {published:?}");
    assert_eq!(class_hash(&lite, &s), before, "the class hash of S is the same");
    let lite2 = Lite::new("csp-tests-bad");
    let (_p2, s2, ph2) = world(&lite2);
    let e =
        checked(&lite2, &[s_line(&s2, &ph2), test(&s2, "15"), absent(&s2)], later).expect_err("another expect fails");
    assert!(e.to_string().contains(&format!("{s2}/moves")), "naming S/moves: {e}");
}

fn warnings_of(p: &Published) -> Vec<String> {
    p.warnings.iter().map(|w| w.to_string()).collect()
}

/// Test lines ALONE for a computed function are told: one warning a function, "N test(s) of <name> are not run and not kept (the
/// first: line 1): this file does not define it. Put its definition, as it is, in the same file". For a class's method and for a
/// plain formula; a wrong expectation stays Ok (not a refusal). None when the definition is in the file, and none for a stored
/// function's test (run and kept).
#[test]
fn test_lines_alone_for_a_computed_function_are_told() {
    let lite = Lite::new("csp-alone");
    let (p, s, ph) = world(&lite);
    let line = |s: &str, day: &str, expect: &str| {
        json!({"test": format!("{s}/moves"), "call": format!(r#"{s}/moves(account: "a", day: {day})"#),
               "expect": {"type": "number", "value": expect}})
        .to_string()
    };
    let later = "2026-11-15T12:00:05.000000Z";
    // a class's method, two tests, one with a wrong expectation: Ok, one warning
    let pub1 = checked(&lite, &[line(&s, "2026-01-02", "40"), line(&s, "2026-01-03", "1")], later)
        .unwrap_or_else(|e| panic!("a wrong expectation stays Ok: {e}"));
    let w = warnings_of(&pub1);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains(&format!("2 tests of {s}/moves are not run and not kept (the first: line 1)")), "{w:?}");
    assert!(w[0].contains("this file does not define it. Put its definition, as it is, in the same file"), "{w:?}");
    // one test of a plain formula
    let g = format!("{HOST}/shop/plainf");
    let sg = serde_json::to_string(&day_sig("EUR")).unwrap();
    publish(
        &lite,
        "g.jsonl",
        &[formula_line(&g, &format!("{p}/moves(account: account, day: day) * 3"), &sg)],
        "2026-11-15T12:00:06.000000Z",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let t = json!({"test": g, "call": format!(r#"{g}(account: "a", day: 2026-01-02)"#), "expect": {"type": "number", "value": "60"}})
        .to_string();
    let pub2 = checked(&lite, &[t], "2026-11-15T12:00:07.000000Z").unwrap_or_else(|e| panic!("{e}"));
    let w = warnings_of(&pub2);
    assert!(
        w.len() == 1 && w[0].contains(&format!("1 test of {g} is not run and not kept (the first: line 1)")),
        "{w:?}"
    );
    // none when the definition is in the file
    let absent = json!({"test": format!("{s}/moves"), "call": format!(r#"{s}/moves(account: "zz", day: 2026-01-02)"#),
                        "expect": {"fault": "E_FORMULA_ABSENT"}})
    .to_string();
    let pub3 = checked(&lite, &[s_line(&s, &ph), line(&s, "2026-01-02", "40"), absent], "2026-11-15T12:00:08.000000Z")
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings_of(&pub3).is_empty(), "{:?}", warnings_of(&pub3));
    // none for a stored function's test (run and kept): P/moves is the EUR function now, with no cell on day 2, so the test is kept
    // with the result `error`, never a refusal and no warning
    let stored_test =
        json!({"test": format!("{p}/moves"), "call": format!(r#"{p}/moves(account: "a", day: 2026-01-02)"#),
                             "expect": {"type": "number", "value": "20"}})
        .to_string();
    let pub4 = checked(&lite, &[stored_test], "2026-11-15T12:00:09.000000Z").unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings_of(&pub4).is_empty(), "{:?}", warnings_of(&pub4));
}
