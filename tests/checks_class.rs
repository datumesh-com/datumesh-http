//! A class published with `checked_by` (SPEC 16.1, 16.2, 16.8, 16.10; provisional; BRIEF-checks.md): the line, what is refused, `describe`,
//! and a check that a class has only since some day. Written from the specification before the source, NOT compiled or run here. The
//! world is `common/checks_world.rs`.
//!
//! 1. the flattened class holds it, its hash is another, and no function's hash is; a class without it has the hash it had;
//! 2. what the text refuses is refused with its code, and nothing is written; the member beside the descriptor, or on a method, is
//!    refused by its name;
//! 3. `describe` shows it, of the class and of one built on it, which has the parent's and its own;
//! 4. a check added later changes no figure and no receipt; as of before, the class has none;
//! 5. a class built on another drops no check, and one it adds for a method that it does not write has no effect on the parent's cells.

#[path = "common/calculus.rs"]
mod calculus;
#[path = "common/checks_world.rs"]
mod checks_world;
mod common;
#[path = "common/crworld.rs"]
mod crworld;

use checks_world as w;
use checks_world::{asking, at, said, says, D1, D3};
use common::lite::{Lite, NOW};
use common::pub031::snapshot;
use common::world::call_path;
use crworld::{class_hash, fn_hash, publish};
use datumesh_core::ClassDescriptor;
use datumesh_store::Store;
use serde_json::{json, Value};

const NUM: &str = r#"{"type":"number","unit":"1"}"#;

fn class_of(lite: &Lite, name: &str) -> ClassDescriptor {
    ClassDescriptor::from_json(&lite.store.class(&class_hash(lite, name)).unwrap().unwrap()).unwrap()
}

fn by(c: &ClassDescriptor) -> Value {
    json!(c.checked_by)
}

/// The ledger's line with this `checked_by` and these methods more.
fn ledger_with(more: Vec<(&'static str, Value)>, checked_by: Value) -> String {
    let mut methods = w::ledger_methods(w::ROWS);
    methods.extend(more);
    w::class_line(&at("ledger"), Some("account"), None, methods, Some(checked_by))
}

// ---- 1. the class -----------------------------------------------------------------------------------------------------------------

#[test]
fn a_check_gives_the_class_another_hash_and_none_of_its_functions() {
    let (with, bare) = (w::books("cc-with", true), w::books("cc-bare", false));
    assert_eq!(by(&class_of(&with, &at("ledger"))), w::ledger_checks());
    assert_eq!(by(&class_of(&with, &at("vat"))), json!({"box": ["as_filed"], "filed": ["as_filed"]}));
    let c = class_of(&bare, &at("ledger"));
    assert!(c.checked_by.is_empty());
    assert!(!String::from_utf8(c.canonical()).unwrap().contains("checked_by"), "absent, not empty");
    assert_ne!(class_hash(&with, &at("ledger")), class_hash(&bare, &at("ledger")));
    for (m, _) in w::ledger_methods(w::ROWS) {
        let f = at(&format!("ledger/{m}"));
        assert_eq!(fn_hash(&with, &f), fn_hash(&bare, &f), "{f}");
    }
    // The same descriptor but for the member: the hash of the class without it is what it is without this feature.
    let mut same = class_of(&with, &at("ledger"));
    same.checked_by.clear();
    assert_eq!(same.hash(), class_hash(&bare, &at("ledger")));
}

// ---- 2. refused -------------------------------------------------------------------------------------------------------------------

#[test]
fn what_the_text_refuses_is_refused_with_its_code_and_nothing_is_written() {
    let lite = Lite::new("cc-refused");
    let text = "\"string\"";
    let more = || {
        vec![
            ("yes", w::formula("this.movement(day) = this.bank(day)", w::day_sig("\"boolean\""))),
            ("amount", w::formula("this.movement(day) * 1", w::day_sig(NUM))),
            ("filed", w::stored(w::day_sig(text))),
            ("signed", w::stored(w::account_sig_of(text))),
        ]
    };
    let cases = [
        ("a method that is not there", json!({"turned": ["filed"]}), "E_CLASS_MEMBER"),
        ("a check that is not there", json!({"movement": ["tax_agrees"]}), "E_CLASS_MEMBER"),
        ("a check that returns a boolean", json!({"movement": ["yes"]}), "E_CLASS_MEMBER"),
        ("a check that returns a number", json!({"movement": ["amount"]}), "E_CLASS_MEMBER"),
        ("a check with an argument that the method has not", json!({"balance": ["filed"]}), "E_CLASS_MEMBER"),
        ("not in ascending order", json!({"movement": ["signed", "filed"]}), "E_CANON_SET"),
        ("twice", json!({"movement": ["filed", "filed"]}), "E_CANON_SET"),
        ("an empty object", json!({}), "E_SCHEMA"),
        ("an empty list", json!({"movement": []}), "E_SCHEMA"),
        ("a text for a list", json!({"movement": "filed"}), "E_SCHEMA"),
        ("a list for an object", json!(["filed"]), "E_SCHEMA"),
        ("a name that is none", json!({"movement": ["Filed"]}), "E_CANON_NAME"),
    ];
    let before = snapshot(&lite);
    for (what, checked_by, code) in &cases {
        let e = publish(&lite, "bad.jsonl", &[ledger_with(more(), checked_by.clone())], w::FIRST)
            .expect_err(&format!("{what}: it must be refused"));
        assert!(e.detail.contains(code), "{what}: {code}: {e}");
        assert_eq!(snapshot(&lite), before, "{what}: a refused file wrote something");
    }
    // Beside the descriptor, or on a method of it, the member would say nothing: it is refused, not passed over.
    let mut beside: Value = serde_json::from_str(&w::ledger_line(w::PFX, w::ROWS, false)).unwrap();
    beside["checked_by"] = w::ledger_checks();
    let mut on_a_method: Value = serde_json::from_str(&w::ledger_line(w::PFX, w::ROWS, false)).unwrap();
    on_a_method["descriptor"]["methods"]["movement"]["checked_by"] = json!(["bank_agrees"]);
    let function = json!({"function": at("plain"), "signature": w::account_sig(), "checked_by": ["signed"]});
    for line in [beside, on_a_method, function] {
        let e = publish(&lite, "bad.jsonl", &[line.to_string()], w::FIRST).expect_err("the member has no place there");
        assert!(e.detail.contains("checked_by"), "it says which member: {e}");
        assert_eq!(snapshot(&lite), before, "a refused file wrote something: {e}");
    }
    // The same methods with a right one are taken: a check may take fewer arguments, and may have a check.
    let right =
        json!({"balance": ["signed"], "bank_agrees": ["filed"], "movement": ["bank_agrees", "filed", "signed"]});
    publish(&lite, "good.jsonl", &[ledger_with(more(), right.clone())], w::FIRST).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(by(&class_of(&lite, &at("ledger"))), right);
}

// ---- 3. describe --------------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn describe_shows_the_checks_of_a_class_and_of_one_built_on_it() {
    let m = w::world("cc-describe").await;
    for (class, recorded, want) in [
        ("ledger", "row", Some(w::ledger_checks())),
        ("tax_ledger", "row", Some(w::ledger_checks())),
        ("vat", "sale", Some(json!({"box": ["as_filed"], "filed": ["as_filed"]}))),
    ] {
        let v = m.get(&format!("/describe/{}", call_path(&at(class)))).await;
        assert_eq!(v["kind"], "class", "{v}");
        assert_eq!(v["descriptor"].get("checked_by"), want.as_ref(), "{class}: {v}");
        // The hash is that of the descriptor shown.
        let shown = ClassDescriptor::from_json(&serde_json::to_vec(&v["descriptor"]).unwrap()).unwrap();
        assert_eq!(v["class_hash"], shown.hash().as_str(), "{class}");
        assert!(v["methods"][recorded].is_object(), "{class}: the methods as ever: {v}");
        assert!(v["methods"].as_object().unwrap().values().all(|x| x.get("checked_by").is_none()), "{class}: {v}");
    }
    let bare = w::serve_with(w::books("cc-describe-bare", false), None, |_| {}).await;
    let v = bare.get(&format!("/describe/{}", call_path(&at("ledger")))).await;
    assert!(!v.to_string().contains("checked_by"), "{v}");
}

// ---- 4. a check added later -----------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_added_later_changes_no_figure_and_is_on_no_way_before() {
    let m = w::serve_with(w::books("cc-later", false), None, |_| {}).await;
    let balance = w::cell("ledger/balance", "account=1200");
    let none = said([0; 4], &[]);
    let r = says(&m, &asking(&balance), "1557", &none, "no check yet").await;
    let (hash, receipt) = (fn_hash(&m.lite, &at("ledger/movement")), r.json["receipt"].clone());
    w::feed(&m, &[w::ledger_line(w::PFX, w::ROWS, true)], "2026-11-15T12:00:02.000000Z");
    assert_eq!(fn_hash(&m.lite, &at("ledger/movement")), hash);
    let r = says(&m, &asking(&balance), "1557", &w::of_1200(), "the class has a check now").await;
    assert_eq!(r.json["receipt"], receipt, "the figure and its receipt are what they were");
    let before = format!("{balance}&asof=2026-11-15T12:00:01.000000Z");
    let after = format!("{balance}&asof=2026-11-15T12:00:03.000000Z");
    says(&m, &asking(&before), "1557", &none, "as of before").await;
    says(&m, &asking(&after), "1557", &w::of_1200(), "as of after").await;
    // The class built on it before has none until it is defined again.
    let tax = asking(&w::cell("tax_ledger/balance", "account=1200"));
    says(&m, &tax, "1607", &none, "a class defined before its parent's check").await;
    let again = w::tax_ledger_line(w::PFX, &class_hash(&m.lite, &at("ledger")));
    w::feed(&m, &[again], "2026-11-15T12:00:04.000000Z");
    says(&m, &tax, "1607", &said([2, 1, 0, 1], &[]), "defined again").await;
    // And the check is taken off: what was, was.
    w::feed(&m, &[w::ledger_line(w::PFX, w::ROWS, false)], "2026-11-15T12:00:06.000000Z");
    says(&m, &asking(&balance), "1557", &none, "no check any more").await;
    says(&m, &asking(&after), "1557", &w::of_1200(), "as of when there was one").await;
}

// ---- 5. built on another ----------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_class_built_on_another_adds_checks_and_drops_none() {
    let lite = w::books("cc-sub", true);
    let parent = class_hash(&lite, &at("ledger"));
    let text = "\"string\"";
    // `own` writes the movement again, as the parent's alone, and adds a check to it; `idle` only adds the check.
    let own =
        vec![("movement", w::formula("super.movement(day)", w::day_sig(NUM))), ("filed", w::stored(w::day_sig(text)))];
    let idle = vec![("filed", w::stored(w::day_sig(text)))];
    let added = json!({"movement": ["filed"]});
    let said_word = |class: &str, day: &str, word: &str| {
        let args = [("account", "string", "1200"), ("day", "date", day)];
        w::line(w::PFX, &format!("{class}/filed"), &args, ("string", word), w::OPEN)
    };
    let lines = [
        w::class_line(&at("own"), None, Some(&parent), own, Some(added.clone())),
        w::class_line(&at("idle"), None, Some(&parent), idle, Some(added)),
        said_word("own", D1, "not_agreed"),
        said_word("own", D3, "agreed"),
        said_word("idle", D1, "not_agreed"),
    ];
    publish(&lite, "sub.jsonl", &lines, NOW).unwrap_or_else(|e| panic!("{e}"));
    let both = json!({"movement": ["bank_agrees", "filed"]});
    assert_eq!(by(&class_of(&lite, &at("own"))), both);
    assert_eq!(by(&class_of(&lite, &at("idle"))), both);
    let m = w::serve_with(lite, None, |_| {}).await;
    let (first, third) = (format!("account=1200&day={D1}"), format!("account=1200&day={D3}"));
    let call = |f: &str, day: &str| w::day_call(w::PFX, f, "1200", day);
    let day = asking(&w::cell("own/movement", &first));
    says(&m, &day, "100", &said([1, 0, 1, 0], &[call("own/filed", D1)]), "the bank agrees, filed does not").await;
    let day = asking(&w::cell("own/movement", &third));
    says(&m, &day, "1200", &said([1, 0, 1, 0], &[call("own/bank_agrees", D3)]), "and the other way round").await;
    // The movement of an object of `idle` is the parent's cell, the same for every class: its checks are the parent's.
    let object = asking(&w::call(&format!(r#"{}("1200").movement({D1})"#, at("idle"))));
    says(&m, &object, "100", &said([1, 0, 0, 0], &[]), "the added check has no effect").await;
}
