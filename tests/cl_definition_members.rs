//! Nothing written in a definition is passed over silently (the implementer's request of 25 Dec; written before the source was
//! compiled, tests unreleased). `PublishError::detail` of a class line with an inline method:
//! 1. a member the method does not have is refused, the text holding the member's name, the method and the known members:
//!    `{"formula","signature","aplies_from"}`, `{"stored","note"}`, `{"fn"}`; nothing of the file is written. A misspelt member of
//!    the descriptor itself is `E_SCHEMA`. The two known forms, and `applies_from` on a real override, are accepted as before.
//! 2. `applies_from`, each refused with a text that says why: a class without a parent ("has no parent"); a method the parent does
//!    not have ("has no method"); beside `stored`; a number for a string; "2026-13-01"; "2026-01" for a date.

mod common;
#[path = "common/crworld.rs"]
mod crworld;

use common::lite::*;
use common::pub031::snapshot;
use crworld::*;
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

fn base(lite: &Lite) -> (String, String) {
    let p = shop("acct");
    let line = class_line(
        &p,
        None,
        json!({"moves": {"stored": day_sig()},
               "balance": {"formula": "if day <= 2026-01-01 then this.moves(day) else this.balance(day - 1 d) + this.moves(day)",
                           "signature": day_sig()}}),
    );
    publish(lite, "p.jsonl", &[line], BASE_T).unwrap_or_else(|e| panic!("{e}"));
    let ph = class_hash(lite, &p);
    (p, ph)
}

fn refused(lite: &Lite, line: String) -> String {
    let before = snapshot(lite);
    let e = publish(lite, "bad.jsonl", &[line], NOW).expect_err("refused");
    assert_eq!(snapshot(lite), before, "nothing is written: {e}");
    e.detail
}

/// A member the method does not have: named, with the method and the known members.
#[test]
fn an_unknown_member_of_an_inline_method_is_refused_by_name() {
    let lite = Lite::new("cl-dm-unknown");
    let c = shop("solo");
    for (method, member) in [
        (json!({"formula": "1", "signature": day_sig(), "aplies_from": "2026-01-03"}), "aplies_from"),
        (json!({"fn": "abc"}), "fn"),
    ] {
        let line = class_line(&c, None, json!({"m": method}));
        let why = refused(&lite, line);
        assert!(why.contains(member), "the member {member} is named: {why}");
        assert!(why.contains('m'), "{why}");
        assert!(
            why.contains("formula") && why.contains("signature") && why.contains("stored"),
            "the known members: {why}"
        );
    }
}

/// A member that is not read and is no slip of a known one (`note`) is a WARNING, once for each name; the method is published.
#[test]
fn an_unread_member_of_an_inline_method_is_a_warning() {
    let lite = Lite::new("cl-dm-inline-warn");
    let c = shop("solo");
    let line =
        class_line(&c, None, json!({"m": {"stored": day_sig(), "note": "x"}, "n": {"stored": day_sig(), "note": "y"}}));
    let p = publish(&lite, "w.jsonl", &[line], BASE_T).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(p.warnings.len(), 1, "{:?}", p.warnings);
    assert!(p.warnings[0].contains("2 inline methods have the member note, which is not read"), "{:?}", p.warnings);
    assert!(p.warnings[0].contains("the first: line 1"), "{:?}", p.warnings);
}

/// A misspelt member of the descriptor itself is E_SCHEMA.
#[test]
fn a_misspelt_member_of_the_descriptor_is_a_schema_error() {
    let lite = Lite::new("cl-dm-schema");
    let c = shop("solo");
    let mut v: Value = serde_json::from_str(&class_line(&c, None, json!({"m": {"stored": day_sig()}}))).unwrap();
    let st = v["descriptor"].as_object_mut().unwrap().remove("steward").unwrap();
    v["descriptor"]["stewart"] = st;
    let why = refused(&lite, v.to_string());
    assert!(why.contains("E_SCHEMA"), "{why}");
}

/// The two known forms, and `applies_from` on a real override, are accepted as before.
#[test]
fn the_known_forms_and_a_real_applies_from_are_accepted() {
    let lite = Lite::new("cl-dm-known");
    let (p, ph) = base(&lite);
    let s = shop("sacct");
    let sub = class_line(
        &s,
        Some(&ph),
        json!({"balance": {"formula": "super.balance(day) + 10", "signature": day_sig(), "applies_from": "2026-01-03"},
               "own": {"stored": day_sig()}}),
    );
    publish(&lite, "s.jsonl", &[sub], NOW).unwrap_or_else(|e| panic!("{e}"));
    let _ = p;
}

fn sub_with(ph: Option<&str>, name: &str, method: Value) -> String {
    class_line(&shop(name), ph, json!({"balance": method}))
}

/// `applies_from`, each refused with a text that says why.
#[test]
fn applies_from_is_refused_with_its_reason() {
    let lite = Lite::new("cl-dm-af");
    let (_p, ph) = base(&lite);
    let ov = |af: Value| json!({"formula": "super.balance(day) + 10", "signature": day_sig(), "applies_from": af});
    // a class without a parent
    let why = refused(&lite, sub_with(None, "nop", ov(json!("2026-01-03"))));
    assert!(why.contains("has no parent"), "{why}");
    // a method the parent does not have
    let line = class_line(
        &shop("nom"),
        Some(&ph),
        json!({"newone": {"formula": "1", "signature": day_sig(), "applies_from": "2026-01-03"}}),
    );
    let why = refused(&lite, line);
    assert!(why.contains("has no method"), "{why}");
    // beside stored
    let why = refused(&lite, sub_with(Some(&ph), "st", json!({"stored": day_sig(), "applies_from": "2026-01-03"})));
    assert!(why.contains("applies_from"), "{why}");
    // a number for a string; a month-day that is no day; a month for a date
    for (i, af) in [json!(20260103), json!("2026-13-01"), json!("2026-01")].into_iter().enumerate() {
        let why = refused(&lite, sub_with(Some(&ph), &format!("bad{i}"), ov(af.clone())));
        assert!(why.contains("applies_from"), "{af}: {why}");
        assert!(why.len() > "applies_from".len() + 10, "says why: {why}");
    }
}

// ---- the lines of a publish-stored file (the second request of 25 Dec) ---------------------------------------------------------

fn with_member(line: &str, member: &str, value: Value) -> String {
    let mut v: Value = serde_json::from_str(line).unwrap();
    v[member] = value;
    v.to_string()
}

fn num_sig() -> String {
    serde_json::to_string(&json!({"args": {"x": {"type": "string", "valid": false}}, "order": ["x"], "returns": {"type": "number", "unit": "1"}}))
        .unwrap()
}

/// Refused, nothing written: a class line with `bonud`, a function line with `note`, a formula line with `tests` and with
/// `applies_from`. The text names the line, the member and the known ones; for `bonud` "did you mean bound?", for `note` no guess.
#[test]
fn an_unknown_member_of_a_line_is_refused_with_the_line_and_the_known_members() {
    let lite = Lite::new("cl-dm-lines");
    let f = format!("{HOST}/f");
    let g = format!("{HOST}/g");
    let good_fn = common::pub031::function_line(&f, &num_sig(), None);
    let class = class_line(&shop("solo"), None, json!({"m": {"stored": day_sig()}}));
    let formula = formula_line(&g, &format!("{f}(x: x)"), &num_sig());
    let cases: Vec<(String, &str, &[&str], bool)> = vec![
        (
            with_member(&class, "bonud", json!("2026-11-15T11:59:59.000000Z")),
            "bonud",
            &["class", "descriptor", "bound"],
            true,
        ),
        (
            with_member(&formula, "applies_from", json!("2026-01-03")),
            "applies_from",
            &["formula", "source", "signature", "bound"],
            false,
        ),
        // what is defined elsewhere, said where it is not read: `source` on a function line
        (
            with_member(
                &good_fn,
                "source",
                json!({"name": "example", "url": "https://example.org/d", "retrieved": "2026-01-01T00:00:00.000000Z"}),
            ),
            "source",
            &["function", "signature", "bound"],
            false,
        ),
    ];
    for (bad, member, known, guess) in cases {
        // the bad line is line 2 of a file whose first line is good (a function the formula line reads)
        let before = snapshot(&lite);
        let first = common::pub031::function_line(&f, &num_sig(), None);
        let lines = if bad.contains("\"formula\"") {
            vec![first, bad.clone()]
        } else {
            vec![good_fn.replace(&f, &format!("{HOST}/h")), bad.clone()]
        };
        let e = publish(&lite, "bad.jsonl", &lines, BASE_T).expect_err(member);
        assert_eq!(e.line, 2, "{member}: {e}");
        assert!(e.detail.contains(member), "{member}: {}", e.detail);
        for k in known {
            assert!(e.detail.contains(k), "{member}: the known member {k}: {}", e.detail);
        }
        assert_eq!(e.detail.contains("did you mean bound?"), guess, "{member}: {}", e.detail);
        assert_eq!(snapshot(&lite), before, "nothing is written: {member}");
    }
}

/// Not read and no slip of a known member: a WARNING, once for each name: `note` on a function line, `tests` on a formula line,
/// and `description` on each of the three kinds (`description` on a class line too, though close to `descriptor`). A name on
/// lines of more than one kind: "3 places have the member note, ...".
#[test]
fn other_unread_members_of_lines_are_warnings() {
    let lite = Lite::new("cl-dm-line-warn");
    let f = format!("{HOST}/f");
    let g = format!("{HOST}/g");
    let c = shop("solo");
    let lines = vec![
        with_member(&common::pub031::function_line(&f, &num_sig(), None), "description", json!("d")),
        with_member(&formula_line(&g, &format!("{f}(x: x)"), &num_sig()), "description", json!("d")),
        with_member(&class_line(&c, None, json!({"m": {"stored": day_sig()}})), "description", json!("d")),
    ];
    let p = publish(&lite, "d.jsonl", &lines, BASE_T).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        p.warnings.iter().any(|w| w.contains("3 places have the member description, which is not read")),
        "{:?}",
        p.warnings
    );
    let lite = Lite::new("cl-dm-line-warn2");
    let lines = vec![
        with_member(&common::pub031::function_line(&f, &num_sig(), None), "note", json!("x")),
        with_member(&formula_line(&g, &format!("{f}(x: x)"), &num_sig()), "tests", json!([])),
    ];
    let p = publish(&lite, "n.jsonl", &lines, BASE_T).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        p.warnings
            .iter()
            .any(|w| w.contains("1 function line has the member note, which is not read (the first: line 1)")),
        "{:?}",
        p.warnings
    );
    assert!(p.warnings.iter().any(|w| w.contains("1 formula line has the member tests")), "{:?}", p.warnings);
}

/// Never refused, but told: 3 cell lines with `recorded_on` (the first on line 5) and 1 with `valid` publish as before, and
/// `Published::warnings` has exactly those two entries. A cell line with each known member gives none.
#[test]
fn unread_members_of_cell_lines_are_warned_of_not_refused() {
    let lite = Lite::new("cl-dm-warn");
    let f = format!("{HOST}/f");
    let sg = num_sig();
    let cell = |x: &str| cell_line(&f, &[("x", "string", x)], ("number", "1"));
    let mut lines = vec![common::pub031::function_line(&f, &sg, None), cell("a"), cell("b"), cell("c")];
    for x in ["d", "e", "f"] {
        lines.push(with_member(&cell(x), "recorded_on", json!("2026-01-01")));
    }
    lines.push(with_member(&cell("g"), "valid", json!({})));
    let p = publish(&lite, "warn.jsonl", &lines, BASE_T).unwrap_or_else(|e| panic!("published as before: {e}"));
    assert_eq!(p.warnings.len(), 2, "{:?}", p.warnings);
    assert_eq!(
        p.warnings[0], "3 cell lines have the member recorded_on, which is not read (the first: line 5)",
        "{:?}",
        p.warnings
    );
    assert!(p.warnings[1].starts_with("1 cell line has the member valid, "), "{:?}", p.warnings);
    // each known member: none
    let lite = Lite::new("cl-dm-known-cell");
    let mut c = cell("a");
    for (k, v) in [
        ("tx", "2026-11-15T11:59:58.000000Z"),
        ("asof", "2026-11-15T11:59:58.000000Z"),
        ("issued", "2026-11-15T11:59:58.000000Z"),
    ] {
        c = with_member(&c, k, json!(v));
    }
    let p = publish(&lite, "known.jsonl", &[common::pub031::function_line(&f, &sg, None), c], BASE_T).unwrap();
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
}

/// A `test`, a `catalog` and a `descriptor` line are accepted as before. (A `close` line: I do not know its form.)
#[test]
fn the_other_line_kinds_are_accepted_as_before() {
    let lite = Lite::new("cl-dm-kinds");
    let f = format!("{HOST}/f");
    let d = common::pub031::stored_descriptor(&num_sig());
    let lines = vec![
        common::pub031::function_line(&f, &num_sig(), None),
        catalog_line_of(&f, "function", json!({"args": {"x": "the x"}})),
        common::pub031::descriptor_line(&d),
        cell_line(&f, &[("x", "string", "a")], ("number", "1")),
        json!({"test": f, "call": format!("{f}(x: \"a\")"), "expect": {"type": "number", "value": "1"}}).to_string(),
    ];
    publish(&lite, "kinds.jsonl", &lines, BASE_T).unwrap_or_else(|e| panic!("{e}"));
}

/// Known members, no warning and no refusal: a cell with a `source` (name, url, retrieved not later than issued; the name's
/// publisher is not the source itself), a withdrawal (a cell that has a version already, at a later tx, no `value`), and a
/// `{"close": "<ns>/<name>"}` line, that member alone.
#[test]
fn a_source_a_withdrawal_and_a_close_are_known_and_give_no_warning() {
    let lite = Lite::new("cl-dm-source");
    let f = format!("{HOST}/f");
    let sg = num_sig();
    let cell = cell_line(&f, &[("x", "string", "a")], ("number", "1"));
    let sourced = with_member(
        &cell,
        "source",
        json!({"name": "example.org", "url": "https://example.org/data", "retrieved": "2026-11-15T11:59:57.000000Z"}),
    );
    let p = publish(&lite, "src.jsonl", &[common::pub031::function_line(&f, &sg, None), sourced], BASE_T)
        .unwrap_or_else(|e| panic!("a cell with a source: {e}"));
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    // a withdrawal of that cell at a later tx
    let w = with_member(
        &with_member(&withdrawal_line(&f, &[("x", "string", "a")], "gone"), "tx", json!("2026-11-15T12:00:01.000000Z")),
        "asof",
        json!("2026-11-15T12:00:01.000000Z"),
    );
    let p =
        publish(&lite, "wd.jsonl", &[w], "2026-11-15T12:00:01.000000Z").unwrap_or_else(|e| panic!("a withdrawal: {e}"));
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    // a close line
    let p = publish(&lite, "close.jsonl", &[json!({"close": f}).to_string()], "2026-11-15T12:00:02.000000Z")
        .unwrap_or_else(|e| panic!("a close line: {e}"));
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
}
