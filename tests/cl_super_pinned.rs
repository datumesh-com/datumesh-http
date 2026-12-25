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

/// A definition's own tests: the same figure. A test whose `inputs` give the parent's cell 7 expects 14 and passes; another expect
/// fails. (Test lines only, published after the rebinding: S is not defined again, which would pin to the new function.)
#[test]
fn a_definitions_tests_keep_the_pin() {
    let lite = Lite::new("csp-tests");
    let (p, s, _ph) = world(&lite);
    let test = |expect: &str| {
        json!({"test": format!("{s}/moves"), "call": format!(r#"{s}/moves(account: "a", day: 2026-01-02)"#),
               "inputs": {format!(r#"{p}/moves(account: "a", day: 2026-01-02)"#): {"type": "number", "value": "7"}},
               "expect": {"type": "number", "value": expect}})
        .to_string()
    };
    let absent = json!({"test": format!("{s}/moves"), "call": format!(r#"{s}/moves(account: "zz", day: 2026-01-02)"#),
                        "expect": {"fault": "E_FORMULA_ABSENT"}})
    .to_string();
    // test lines for the S defined at T_B (not defined again): its tests run against the pin to the function of that definition
    let later = "2026-11-15T12:00:05.000000Z";
    checked(&lite, &[test("14"), absent.clone()], later).unwrap_or_else(|e| panic!("the pin gives 7 doubled, 14: {e}"));
    let lite2 = Lite::new("csp-tests-bad");
    let (_p2, s2, _ph2) = world(&lite2);
    let bad = json!({"test": format!("{s2}/moves"), "call": format!(r#"{s2}/moves(account: "a", day: 2026-01-02)"#),
                     "inputs": {format!(r#"{}/moves(account: "a", day: 2026-01-02)"#, shop("pp")): {"type": "number", "value": "7"}},
                     "expect": {"type": "number", "value": "15"}})
    .to_string();
    assert!(checked(&lite2, &[bad, absent], later).is_err(), "another expect fails");
}
