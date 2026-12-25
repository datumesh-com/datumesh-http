//! "It depends on when the override was defined" (the owner's question of 25 Dec). Parent `base` (stored `b` = 10, `a` =
//! `this.b() * 2`, and `ad(day)` = the same with a plain date argument). At T1 the subclass `sub` is defined overriding nothing
//! of these; at T2 (later) it is defined again with `b = base/b + 1000`. The test PRINTS what each question gives (run with
//! `--nocapture`) and then asserts the owner's expectations, so a difference shows as a failure with the figures:
//!   as of between T1 and T2: 20; as of after T2: 2020; no asof: 2020; `ad(day)` with a day before T2 given as a plain
//!   argument and asked now: 2020 (the definition is today's though the day is past); a figure given between T1 and T2 and
//!   asked again as of then, after T2 (2020), and as of between again: 20 with the SAME receipt; `sub` as of before T1: "not
//!   bound", a clear answer.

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
fn sku_sig() -> Value {
    json!({"args": {"sku": {"type": "string", "valid": false}}, "order": ["sku"], "returns": {"type": "number", "unit": "1"}})
}
fn ad_sig() -> Value {
    json!({"args": {"sku": {"type": "string", "valid": false}, "day": {"type": "date", "valid": false}}, "order": ["sku", "day"],
           "returns": {"type": "number", "unit": "1"}})
}
fn class_line(name: &str, parent: Option<&str>, methods: Value) -> String {
    let mut d = json!({"methods": methods, "steward": {"namespace": HOST, "process": format!("https://{HOST}/classes/change")}});
    match parent {
        None => {
            d["keys"] = json!({"sku": {"key_normalisation": "none", "type": "string"}});
            d["order"] = json!(["sku"]);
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
const BEFORE_T1: &str = "2026-11-15T12:00:00.500000Z";
const T1: &str = "2026-11-15T12:00:01.000000Z";
const BETWEEN: &str = "2026-11-15T12:00:02.000000Z";
const T2: &str = "2026-11-15T12:00:03.000000Z";
const AFTER: &str = "2026-11-15T12:00:04.000000Z";

/// What a call gives: (status, outcome, value, the receipt hash when there is one, the error when there is one).
struct Gave {
    status: u16,
    outcome: String,
    value: Option<String>,
    receipt: Option<String>,
    error: Option<String>,
    text: String,
}

async fn give(m: &Served, call: &str, asof: Option<&str>) -> Gave {
    let a = ask(m, &path(call, asof)).await;
    let receipt = a.v.get("receipt").filter(|r| r.is_object()).map(|_| a.receipt_hash());
    Gave {
        status: a.status,
        outcome: a.outcome().to_string(),
        value: a.value().map(str::to_string),
        receipt,
        error: a.error().map(str::to_string),
        text: a.text.clone(),
    }
}

fn show(what: &str, g: &Gave) {
    eprintln!(
        "GIVES {what}: status {} outcome {} value {:?} error {:?} receipt {:?}",
        g.status,
        g.outcome,
        g.value,
        g.error,
        g.receipt.as_deref().map(|r| &r[..12])
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_subclass_gives_depending_on_when_the_override_was_defined() {
    let lite = Lite::new("cl-lb-asof");
    let (base, s) = (shop("base"), shop("sub"));
    let line = class_line(
        &base,
        None,
        json!({"b": {"stored": sku_sig()}, "a": {"formula": "this.b() * 2", "signature": sku_sig()},
               "ad": {"formula": "this.b() * 2", "signature": ad_sig()}}),
    );
    publish(
        &lite,
        "base.jsonl",
        &[line, cell_line(&format!("{base}/b"), &[("sku", "string", "A")], ("number", "10"))],
        BASE_T,
    )
    .unwrap_or_else(|e| panic!("base: {e}"));
    let bh = class_hash(&lite, &base);
    // T1: the subclass overrides nothing of these (it adds a method of its own, so that it is a class)
    publish(
        &lite,
        "sub1.jsonl",
        &[class_line(&s, Some(&bh), json!({"extra": {"formula": "1", "signature": sku_sig()}}))],
        T1,
    )
    .unwrap_or_else(|e| panic!("sub at T1: {e}"));
    // T2: defined again, now with b = base/b + 1000
    let b1010 = json!({"formula": format!("{base}/b(sku: sku) + 1000"), "signature": sku_sig()});
    publish(
        &lite,
        "sub2.jsonl",
        &[class_line(&s, Some(&bh), json!({"extra": {"formula": "1", "signature": sku_sig()}, "b": b1010}))],
        T2,
    )
    .unwrap_or_else(|e| panic!("sub at T2: {e}"));
    let m = build_served(lite, None, |_| {}).await;

    let call = format!("{s}(A).a()");
    let between = give(&m, &call, Some(BETWEEN)).await;
    show("a as of between T1 and T2", &between);
    let after = give(&m, &call, Some(AFTER)).await;
    show("a as of after T2", &after);
    let latest = give(&m, &call, None).await;
    show("a with no asof", &latest);
    let day = give(&m, &format!("{s}(A).ad(2026-11-14)"), None).await;
    show("ad(day before T2), asked now", &day);
    let again = give(&m, &call, Some(BETWEEN)).await;
    show("a as of between, asked again after T2 was asked", &again);
    let before = give(&m, &call, Some(BEFORE_T1)).await;
    show("a as of before T1", &before);
    let b_before = give(&m, &format!("{s}(A).b()"), Some(BETWEEN)).await;
    show("b as of between (the inherited b)", &b_before);
    eprintln!("RAW before T1: {}", before.text);

    // the owner's expectations
    assert_eq!(between.value.as_deref(), Some("20"), "between: {}", between.text);
    assert_eq!(after.value.as_deref(), Some("2020"), "after: {}", after.text);
    assert_eq!(latest.value.as_deref(), Some("2020"), "no asof: {}", latest.text);
    assert_eq!(day.value.as_deref(), Some("2020"), "a past day as a plain argument, asked now: {}", day.text);
    assert_eq!(again.value.as_deref(), Some("20"), "{}", again.text);
    assert_eq!(again.receipt, between.receipt, "the same receipt as the first time");
    assert_ne!(before.status, 200, "before T1 the subclass is not bound: {}", before.text);
    assert!(before.text.contains("bound") || before.text.contains("E_NAME_UNBOUND"), "a clear answer: {}", before.text);
}
