//! `POST /x/calc` over a class's open key, and a method whose `super` is pinned (the implementer's request of 25 Dec; written
//! before the source was compiled, tests unreleased).
//! 1. calc of `sum(acct/balance(account: *, day: 2026-01-05))`: sum 600, count 2, a filter (400), a subclass with `super.balance(day)
//!    + 10` (a 250, b 450: 700), an asof before `b` was recorded (200), a class without `objects_from`: 400 `E_FORMULA_UNBOUNDED`.
//!    Class `acct`: `opened`, `moves` stored, `balance` reads itself the day before; `extent.objects_from: ["opened"]`; accounts `a` (moves
//!    100, 50, -20, 30, 40 on 1 to 5 January) and `b` = 2a.
//! 2. a method whose `super` is pinned to the parent's function: P stored `moves`; S's `moves` = `super.moves(day) * 2`: (a) calc of
//!    `S/moves(account: "a", day: ...)` gives the double; (b) a class line of S with tests whose `inputs` give `P/moves(...)` a value
//!    passes, and with another `expect` fails; (c) P/moves bound again to another function after S: the pin still answers from the first.

mod common;
#[path = "common/crworld.rs"]
mod crworld;

use common::lite::*;
use common::pub031::{opts, write};
use common::readpath::*;
use crworld::*;
use datumesh_http::publish::{publish_stored_checked, PublishError, Published};
use serde_json::{json, Value};

fn shop(name: &str) -> String {
    format!("{HOST}/shop/{name}")
}
fn acct_sig() -> Value {
    json!({"args": {"account": {"type": "string", "valid": false}}, "order": ["account"], "returns": {"type": "number", "unit": "1"}})
}
fn day_sig() -> Value {
    json!({"args": {"account": {"type": "string", "valid": false}, "day": {"type": "date", "valid": false}},
           "order": ["account", "day"], "returns": {"type": "number", "unit": "1"}})
}
fn class_line(name: &str, parent: Option<&str>, methods: Value, from: bool) -> String {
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
    if from {
        d["extent"] = json!({"objects_from": ["opened"]});
    }
    json!({"class": name, "descriptor": d}).to_string()
}

const BALANCE: &str = "if day <= 2026-01-01 then this.moves(day) else this.balance(day - 1 d) + this.moves(day)";
const T_A: &str = "2026-11-15T11:59:59.000000Z";
const T_B: &str = "2026-11-15T12:00:02.000000Z";
const BETWEEN: &str = "2026-11-15T12:00:01.000000Z";
const DAYS: [&str; 5] = ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04", "2026-01-05"];

fn acct_methods() -> Value {
    json!({"opened": {"stored": acct_sig()}, "moves": {"stored": day_sig()},
           "balance": {"formula": BALANCE, "signature": day_sig()}})
}

fn rows(c: &str, who: &str, k: i64, at_class: bool) -> Vec<String> {
    let _ = at_class;
    let mut lines = vec![cell_line(&format!("{c}/opened"), &[("account", "string", who)], ("number", "1"))];
    for (d, v) in DAYS.iter().zip([100, 50, -20, 30, 40]) {
        lines.push(cell_line(
            &format!("{c}/moves"),
            &[("account", "string", who), ("day", "date", d)],
            ("number", &(k * v).to_string()),
        ));
    }
    lines
}

async fn world(label: &str, with_from: bool) -> (Served, String) {
    let lite = Lite::new(label);
    let c = shop("acct");
    let mut first = vec![class_line(&c, None, acct_methods(), with_from)];
    first.extend(rows(&c, "a", 1, true));
    publish(&lite, "a.jsonl", &first, T_A).unwrap_or_else(|e| panic!("{e}"));
    publish(&lite, "b.jsonl", &rows(&c, "b", 2, false), T_B).unwrap_or_else(|e| panic!("{e}"));
    let ph = class_hash(&lite, &c);
    let s1 = shop("s1");
    let sub = class_line(
        &s1,
        Some(&ph),
        json!({"balance": {"formula": "super.balance(day) + 10", "signature": day_sig()}}),
        with_from,
    );
    publish(&lite, "s1.jsonl", &[sub], "2026-11-15T12:00:03.000000Z").unwrap_or_else(|e| panic!("{e}"));
    (build_served(lite, None, |_| {}).await, c)
}

async fn calc(m: &Served, formula: &str, asof: Option<&str>) -> (u16, Value) {
    let mut body = json!({"formula": formula});
    if let Some(a) = asof {
        body["asof"] = json!(a);
    }
    let r = m.http.post(format!("{}/x/calc", m.base)).json(&body).send().await.unwrap();
    let st = r.status().as_u16();
    (st, serde_json::from_slice(&r.bytes().await.unwrap()).unwrap_or(Value::Null))
}

fn value(v: &Value) -> String {
    match &v["value"] {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calc_over_a_classs_open_key() {
    let (m, c) = world("cco-main", true).await;
    let sum = format!("sum({c}/balance(account: *, day: 2026-01-05))");
    let (st, v) = calc(&m, &sum, None).await;
    assert_eq!((st, value(&v)), (200, "600".to_string()), "{v}");
    let (st, v) = calc(&m, &format!("count({c}/balance(account: *, day: 2026-01-05))"), None).await;
    assert_eq!((st, value(&v)), (200, "2".to_string()), "{v}");
    let (st, v) = calc(&m, &format!("sum(filter({c}/balance(account: *, day: 2026-01-05), v -> v > 300))"), None).await;
    assert_eq!((st, value(&v)), (200, "400".to_string()), "{v}");
    let (st, v) = calc(&m, &format!("sum({}/balance(account: *, day: 2026-01-05))", shop("s1")), None).await;
    assert_eq!((st, value(&v)), (200, "700".to_string()), "a subclass: {v}");
    // the list as of before `b` was recorded: `a` alone
    let (st, v) = calc(&m, &sum, Some(BETWEEN)).await;
    assert_eq!((st, value(&v)), (200, "200".to_string()), "{v}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_class_without_a_list_is_400_unbounded() {
    let (m, c) = world("cco-nolist", false).await;
    let (st, v) = calc(&m, &format!("sum({c}/balance(account: *, day: 2026-01-05))"), None).await;
    assert_eq!(st, 400, "{v}");
    assert!(v.to_string().contains("E_FORMULA_UNBOUNDED"), "{v}");
}

// ---- 2. a method whose `super` is pinned -----------------------------------------------------------------------------------------

fn pair(lite: &Lite) -> (String, String, String) {
    let (p, s) = (shop("pp"), shop("ss"));
    let pl = class_line(&p, None, json!({"moves": {"stored": day_sig()}}), false);
    let cells: Vec<String> = DAYS
        .iter()
        .zip(["10", "20", "30", "40", "50"])
        .map(|(d, v)| {
            cell_line(&format!("{p}/moves"), &[("account", "string", "a"), ("day", "date", d)], ("number", v))
        })
        .collect();
    let mut first = vec![pl];
    first.extend(cells);
    publish(lite, "pp.jsonl", &first, T_A).unwrap_or_else(|e| panic!("{e}"));
    let ph = class_hash(lite, &p);
    (p, s, ph)
}

fn s_line(s: &str, ph: &str) -> String {
    class_line(s, Some(ph), json!({"moves": {"formula": "super.moves(day) * 2", "signature": day_sig()}}), false)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calc_of_a_method_whose_super_is_pinned_gives_the_double() {
    let lite = Lite::new("cco-pin");
    let (_p, s, ph) = pair(&lite);
    publish(&lite, "ss.jsonl", &[s_line(&s, &ph)], T_B).unwrap_or_else(|e| panic!("{e}"));
    let m = build_served(lite, None, |_| {}).await;
    let (st, v) = calc(&m, &format!(r#"{s}/moves(account: "a", day: 2026-01-02)"#), None).await;
    assert_eq!((st, value(&v)), (200, "40".to_string()), "(a) the double of 20: {v}");
}

fn checked(lite: &Lite, lines: &[String], clock: &'static str) -> Result<Published, PublishError> {
    let f = write(lite, "checked.jsonl", lines);
    publish_stored_checked(&*lite.store, &lite.key, HOST, &[HOST.to_string()], &f, &opts(clock))
}

/// A test whose `inputs` give the parent's cell a value: with the right `expect` the class line passes, with another it fails.
#[test]
fn a_test_with_the_parents_cell_as_an_input_passes_and_fails_as_expected() {
    let lite = Lite::new("cco-pin-tests");
    let (p, s, ph) = pair(&lite);
    let test = |expect: &str| {
        json!({"test": format!("{s}/moves"), "call": format!(r#"{s}/moves(account: "a", day: 2026-01-02)"#),
               "inputs": {format!(r#"{p}/moves(account: "a", day: 2026-01-02)"#): {"type": "number", "value": "7"}},
               "expect": {"type": "number", "value": expect}})
        .to_string()
    };
    let absent = json!({"test": format!("{s}/moves"), "call": format!(r#"{s}/moves(account: "zz", day: 2026-01-02)"#),
                        "expect": {"fault": "E_FORMULA_ABSENT"}})
    .to_string();
    checked(&lite, &[s_line(&s, &ph), test("14"), absent.clone()], T_B)
        .unwrap_or_else(|e| panic!("7 doubled is 14: {e}"));
    let lite2 = Lite::new("cco-pin-tests-bad");
    let (_p2, s2, ph2) = pair(&lite2);
    let bad = json!({"test": format!("{s2}/moves"), "call": format!(r#"{s2}/moves(account: "a", day: 2026-01-02)"#),
                     "inputs": {format!(r#"{}/moves(account: "a", day: 2026-01-02)"#, shop("pp")): {"type": "number", "value": "7"}},
                     "expect": {"type": "number", "value": "15"}})
    .to_string();
    assert!(checked(&lite2, &[s_line(&s2, &ph2), bad, absent], T_B).is_err(), "another expect fails");
}
