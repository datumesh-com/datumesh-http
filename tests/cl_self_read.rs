//! Methods that read themselves or each other (the owner's C++ rule, 25 Dec; SPEC 16.3 "A method that reads itself",
//! "Circles"), through class files with inline formulas. Figures are the reference tool's; if the code disagrees the test is not
//! to be bent.
//! 1. P (key `account`, stored `moves` 100, 50, -20, 30, 40 on 2026-01-01..05, `balance` reading itself) and S (parent P by
//!    hash, `balance` = `super.balance(day) + 10`): `/cell` of S/balance on 2026-01-05 is 250 (P/balance 200, S/super_balance 240).
//!    (Two files: S names P's class hash, known once P is published.)
//! 2. One class without a parent whose two inline formulas read each other with a changed day: the class line is accepted;
//!    read at a day it comes back to itself, a cycle (`E_FORMULA_CYCLE`).

mod common;
#[path = "common/crworld.rs"]
mod crworld;

use common::lite::*;
use common::readpath::*;
use crworld::*;
use serde_json::{json, Value};

fn shop(name: &str) -> String {
    format!("{HOST}/shop/{name}")
}
fn day_sig() -> Value {
    json!({"args": {"account": {"type": "string", "valid": false}, "day": {"type": "date", "valid": false}},
           "order": ["account", "day"], "returns": {"type": "number", "unit": "1"}})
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

const BASE_T: &str = "2026-11-15T11:59:59.000000Z";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_five_day_class_follows_the_subclass() {
    let lite = Lite::new("cl-sr-five");
    let (p, s) = (shop("acct"), shop("sacct"));
    let line = class_line(
        &p,
        None,
        json!({"moves": {"stored": day_sig()},
               "balance": {"formula": "if day <= 2026-01-01 then this.moves(day) else this.balance(day - 1 d) + this.moves(day)",
                           "signature": day_sig()}}),
    );
    let mut lines = vec![line];
    for (d, v) in ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04", "2026-01-05"]
        .iter()
        .zip(["100", "50", "-20", "30", "40"])
    {
        lines.push(cell_line(&format!("{p}/moves"), &[("account", "string", "a"), ("day", "date", d)], ("number", v)));
    }
    publish(&lite, "p.jsonl", &lines, BASE_T)
        .unwrap_or_else(|e| panic!("a method that reads itself in a class file: {e}"));
    let ph = class_hash(&lite, &p);
    let sub =
        class_line(&s, Some(&ph), json!({"balance": {"formula": "super.balance(day) + 10", "signature": day_sig()}}));
    publish(&lite, "s.jsonl", &[sub], NOW).unwrap_or_else(|e| panic!("{e}"));
    let m = build_served(lite, None, |_| {}).await;
    let get = |f: &str| format!("/cell/{f}?account=a&day=2026-01-05");
    let pb = ask(&m, &get(&format!("{p}/balance"))).await;
    assert_eq!((pb.outcome(), pb.value()), ("ok", Some("200")), "{}", pb.text);
    let sb = ask(&m, &get(&format!("{s}/balance"))).await;
    assert_eq!((sb.outcome(), sb.value()), ("ok", Some("250")), "{}", sb.text);
    let ss = ask(&m, &get(&format!("{s}/super_balance"))).await;
    assert_eq!((ss.outcome(), ss.value()), ("ok", Some("240")), "{}", ss.text);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_inline_formulas_that_read_each_other_with_a_changed_day_are_accepted() {
    let lite = Lite::new("cl-sr-mutual");
    let c = shop("mut");
    let line = class_line(
        &c,
        None,
        json!({"up": {"formula": "this.down(day + 1 d)", "signature": day_sig()},
               "down": {"formula": "this.up(day - 1 d)", "signature": day_sig()}}),
    );
    publish(&lite, "mut.jsonl", &[line], BASE_T).unwrap_or_else(|e| panic!("accepted: {e}"));
    let m = build_served(lite, None, |_| {}).await;
    let r = ask(&m, &format!("/cell/{c}/up?account=a&day=2026-01-03")).await;
    // the mesh answers a cycle as an error with a `cycle` member (the path and what fixes it), not with the code E_FORMULA_CYCLE
    assert!(r.text.contains("\"cycle\""), "it comes back to itself: {}", r.text);
    assert!(r.text.contains("up(") && r.text.contains("down("), "the path names both methods: {}", r.text);
}
