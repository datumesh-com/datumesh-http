//! An override that applies from a day, through a class file (the owner's second ruling, 25 Dec; SPEC 16.3 "An override that
//! applies from a day"): `"applies_from": "2026-01-03"` beside `"formula"` and `"signature"` of an inline method; define writes
//! the comparison into the body. The five-day class of `cl_self_read.rs` with `day` marked `view`; S/balance +10 from 3 January:
//! 230 on day 5 at `/cell`; the receipt of day 2 cites nothing of the override (it is the parent's figure: its one input is the
//! parent's cell receipt); `applies_from` beside `stored` is refused; the public tests rule (publish-stored checked) wants tests
//! for both arms. Figures are the reference tool's; if the code disagrees the test is not to be bent.

mod common;
#[path = "common/crworld.rs"]
mod crworld;

use common::lite::*;
use common::pub031::{opts, snapshot, write};
use common::readpath::*;
use crworld::*;
use datumesh_http::publish::{publish_stored_checked, PublishError, Published};
use serde_json::{json, Value};

fn shop(name: &str) -> String {
    format!("{HOST}/shop/{name}")
}
fn day_sig() -> Value {
    json!({"args": {"account": {"type": "string", "valid": false}, "day": {"type": "date", "valid": false, "view": true}},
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
const DAYS: [&str; 5] = ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04", "2026-01-05"];
const BALANCE_SRC: &str = "if day <= 2026-01-01 then this.moves(day) else this.balance(day - 1 d) + this.moves(day)";

fn base_lines(p: &str) -> Vec<String> {
    let mut lines = vec![class_line(
        p,
        None,
        json!({"moves": {"stored": day_sig()}, "balance": {"formula": BALANCE_SRC, "signature": day_sig()}}),
    )];
    for (d, v) in DAYS.iter().zip(["100", "50", "-20", "30", "40"]) {
        lines.push(cell_line(&format!("{p}/moves"), &[("account", "string", "a"), ("day", "date", d)], ("number", v)));
    }
    lines
}

fn sub_method(from: Option<&str>) -> Value {
    let mut m = json!({"formula": "super.balance(day) + 10", "signature": day_sig()});
    if let Some(d) = from {
        m["applies_from"] = json!(d);
    }
    m
}

async fn served(label: &str) -> (Served, String, String) {
    let lite = Lite::new(label);
    let (p, s) = (shop("acct"), shop("sacct"));
    publish(&lite, "p.jsonl", &base_lines(&p), BASE_T).unwrap_or_else(|e| panic!("{e}"));
    let ph = class_hash(&lite, &p);
    publish(&lite, "s.jsonl", &[class_line(&s, Some(&ph), json!({"balance": sub_method(Some("2026-01-03"))}))], NOW)
        .unwrap_or_else(|e| panic!("an override that applies from a day: {e}"));
    (build_served(lite, None, |_| {}).await, p, s)
}

fn cell_path(f: &str, day: &str) -> String {
    format!("/cell/{f}?account=a&day={day}")
}

/// 100, 150, 140, 180, 230 at `/cell`; the parent's figures are what they were.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_override_applies_from_its_day() {
    let (m, p, s) = served("cl-af-figures").await;
    for (d, want) in DAYS.iter().zip(["100", "150", "140", "180", "230"]) {
        let a = ask(&m, &cell_path(&format!("{s}/balance"), d)).await;
        assert_eq!((a.outcome(), a.value()), ("ok", Some(want)), "{d}: {}", a.text);
    }
    let pb = ask(&m, &cell_path(&format!("{p}/balance"), "2026-01-05")).await;
    assert_eq!(pb.value(), Some("200"));
}

/// The receipt of day 2 cites nothing of the override: its one input is the receipt of `S/super_balance` of the same day (the
/// parent's balance as S sees it), 150, without the +10. (The comparison is in the body.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_receipt_of_an_earlier_day_cites_only_the_parent() {
    let (m, p, s) = served("cl-af-receipt").await;
    let early = ask(&m, &cell_path(&format!("{s}/balance"), "2026-01-02")).await;
    // `super.balance` is the parent's balance as S sees it (the C++ rule): the copy `S/super_balance`, whose own inputs lead
    // to the parent's moves. So the input is that cell's receipt, not the parent's cell of the same day.
    let copy = ask(&m, &cell_path(&format!("{s}/super_balance"), "2026-01-02")).await;
    assert_eq!(early.value(), Some("150"), "{}", early.text);
    assert_eq!(copy.value(), Some("150"), "{}", copy.text);
    assert_eq!(early.inputs(), vec![copy.receipt_hash()], "{}", early.text);
    // a later day rests on the override: its inputs are not the parent's cell alone
    let late = ask(&m, &cell_path(&format!("{s}/balance"), "2026-01-05")).await;
    assert_ne!(late.inputs(), vec![ask(&m, &cell_path(&format!("{p}/balance"), "2026-01-05")).await.receipt_hash()]);
}

/// `applies_from` beside `stored` (or a hash) has no text to write it into: refused at the class line, nothing written.
#[test]
fn applies_from_beside_stored_is_refused() {
    let lite = Lite::new("cl-af-stored");
    let (p, s) = (shop("acct"), shop("sacct"));
    publish(&lite, "p.jsonl", &base_lines(&p), BASE_T).unwrap();
    let ph = class_hash(&lite, &p);
    let before = snapshot(&lite);
    let bad = class_line(&s, Some(&ph), json!({"moves": {"stored": day_sig(), "applies_from": "2026-01-03"}}));
    let e = publish(&lite, "bad.jsonl", &[bad], NOW).expect_err("refused");
    assert_eq!(e.line, 1, "{e}");
    assert_eq!(snapshot(&lite), before, "nothing is written: {e}");
}

fn checked(lite: &Lite, lines: &[String], clock: &'static str) -> Result<Published, PublishError> {
    let f = write(lite, "checked.jsonl", lines);
    publish_stored_checked(&*lite.store, &lite.key, HOST, &[HOST.to_string()], &f, &opts(clock))
}

fn test_line(function: &str, day: &str, expect: &str) -> String {
    json!({"test": function, "call": format!("{function}(account: \"a\", day: {day})"),
           "expect": {"type": "number", "value": expect}})
    .to_string()
}

/// The public tests rule wants tests for both arms: a case before the day and a case from it. With both, the class is accepted.
#[test]
fn the_public_tests_rule_is_met_with_a_case_for_each_arm() {
    let lite = Lite::new("cl-af-tests");
    let (p, s) = (shop("acct"), shop("sacct"));
    let mut base = base_lines(&p);
    base.push(test_line(&format!("{p}/balance"), "2026-01-03", "130"));
    base.push(test_line(&format!("{p}/balance"), "2026-01-01", "100"));
    base.push(
        json!({"test": format!("{p}/balance"), "call": format!("{p}/balance(account: \"zz\", day: 2026-01-03)"),
                     "expect": {"fault": "E_FORMULA_ABSENT"}})
        .to_string(),
    );
    checked(&lite, &base, BASE_T).unwrap_or_else(|e| panic!("base: {e}"));
    let ph = class_hash(&lite, &p);
    let f = format!("{s}/balance");
    let lines = vec![
        class_line(&s, Some(&ph), json!({"balance": sub_method(Some("2026-01-03"))})),
        test_line(&f, "2026-01-01", "100"),
        test_line(&f, "2026-01-02", "150"),
        test_line(&f, "2026-01-05", "230"),
        json!({"test": f, "call": format!("{f}(account: \"zz\", day: 2026-01-05)"), "expect": {"fault": "E_FORMULA_ABSENT"}})
            .to_string(),
    ];
    checked(&lite, &lines, NOW).unwrap_or_else(|e| panic!("tests for both arms: {e}"));
}
