//! The class layer, piece 3: late binding and `super` through a class file (SPEC 16.3 "An override reaches the parent's
//! formulas", 16.2 step 4, 16.8 `rebuilt_from`), written from `ANSWER-super-follows-the-override.md` and the coordinator's
//! rulings of 25 Dec, before the implementation. Only existing entry points are used: `publish` of a class line with inline
//! formula sources (K7), `/cell`, `/describe`, `datumesh_core::verify` as `classes_requests.rs` uses it.
//!
//! Assumptions (provisional): a class answer carries a top-level `rebuilt_from` ({"a": "<P>/a", "super_a": "<P>/a"}), method
//! entries gain no member; a refusal's text carries the code (`E_CLASS_METHOD`, `E_CLASS_FINAL`, `E_CLASS_MEMBER`); the
//! public-tests rule is not applied (these files are published with `publish`, not `publish_stored_checked`), so whether
//! rebuilt methods need tests is not pinned here.
//!
//! The world: `shop/base` (key `sku`): stored `b` (A is 10, Z is 5) and `k` (A is 4); formulas `a = this.b() * 2`,
//! `c = this.a() + 1`, `none = this.k() * 3`, `other = base("Z").b() + 1`. A subclass overrides `b` by `base/b + 1000`.
//!
//! The values are those of the answer: S(A).a() 2020 (P stays 20), S's a = super.a() + 1 is 2021 through S/super_a = 2020.
//! Needs the unreleased formula fix on this branch (`this` in a draft class) and the implementation; see the report.

mod common;
#[path = "common/crworld.rs"]
mod crworld;

use common::lite::*;
use common::pub031::{keys, snapshot};
use common::readpath::*;
use common::world::call_path;
use crworld::*;
use datumesh_store::Store;
use serde_json::{json, Value};

fn shop(name: &str) -> String {
    format!("{HOST}/shop/{name}")
}
fn sku_sig() -> Value {
    json!({"args": {"sku": {"type": "string", "valid": false}}, "order": ["sku"], "returns": {"type": "number", "unit": "1"}})
}
fn steward() -> Value {
    json!({"namespace": HOST, "process": format!("https://{HOST}/classes/change")})
}
fn stored() -> Value {
    json!({"stored": sku_sig()})
}
fn formula(src: &str) -> Value {
    json!({"formula": src, "signature": sku_sig()})
}

const BEFORE_T: &str = "2026-11-15T11:59:59.999999Z";
const BASE_T: &str = "2026-11-15T11:59:59.000000Z";

/// A class line: a base (own key `sku`) or a subclass of `parent`; `extra` members of the descriptor (`final`, `open`).
fn class_over(name: &str, parent: Option<&str>, methods: Vec<(&str, Value)>, extra: Value) -> String {
    let m: serde_json::Map<String, Value> = methods.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    let mut d = json!({"methods": m, "steward": steward()});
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
    if let Value::Object(e) = extra {
        for (k, v) in e {
            d[k] = v;
        }
    }
    json!({"class": name, "descriptor": d}).to_string()
}

fn cell(m: &str, sku: &str, v: &str) -> String {
    cell_line(&format!("{}/{m}", shop("base")), &[("sku", "string", sku)], ("number", v))
}

fn base_methods() -> Vec<(&'static str, Value)> {
    vec![
        ("b", stored()),
        ("k", stored()),
        ("a", formula("this.b() * 2")),
        ("c", formula("this.a() + 1")),
        ("none", formula("this.k() * 3")),
        ("other", formula(&format!("{}(\"Z\").b() + 1", shop("base")))),
    ]
}

fn b_plus_1000() -> Value {
    formula(&format!("{}/b(sku: sku) + 1000", shop("base")))
}

/// The base class published (at `BASE_T`), with its cells.
fn base_world(lite: &Lite, extra: Value) -> String {
    let line = class_over(&shop("base"), None, base_methods(), extra);
    publish(lite, "base.jsonl", &[line, cell("b", "A", "10"), cell("b", "Z", "5"), cell("k", "A", "4")], BASE_T)
        .unwrap_or_else(|e| panic!("base: {e}"));
    class_hash(lite, &shop("base"))
}

fn base_hashes(lite: &Lite) -> Vec<(String, String)> {
    base_methods().iter().map(|(m, _)| (m.to_string(), fn_hash(lite, &format!("{}/{m}", shop("base"))))).collect()
}

async fn get(m: &Served, call: &str) -> Ans {
    ask(m, &path(call, None)).await
}
async fn cell_of(m: &Served, class: &str, method: &str) -> Ans {
    ask(m, &format!("/cell/{class}/{method}?sku=A")).await
}
fn is(a: &Ans, v: &str) {
    assert_eq!((a.outcome(), a.value()), ("ok", Some(v)), "{}", a.text);
}

/// Describe of a class by name.
fn describe_path(id: &str) -> String {
    format!("/describe/{}", call_path(id))
}

// ---------------------------------------------------------------------------------------------------------------------

/// The run of the answer, in a class file with formula sources and a parent, in one step. `sub` overrides `b` (1010):
/// `sub(A).a()` is 2020 (20 today), read from the cell `sub/a`, whose receipt's input is the receipt of `sub/b`; the
/// parent's a stays 20; c (reads a) is 2021 through `sub/a`; `none` (reads `k`, not overridden) keeps the parent's cell, and
/// every function hash of the base is unchanged by the subclass.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_override_reaches_the_inherited_formulas() {
    let lite = Lite::new("cl-lb-run");
    let bh = base_world(&lite, json!({}));
    let before = base_hashes(&lite);
    let (base, s) = (shop("base"), shop("sub"));
    let sub = class_over(&s, Some(&bh), vec![("b", b_plus_1000())], json!({}));
    publish(&lite, "sub.jsonl", &[sub], NOW)
        .unwrap_or_else(|e| panic!("a subclass with a parent and formula sources: {e}"));
    assert_eq!(base_hashes(&lite), before, "every function hash of the base is unchanged");
    let m = build_served(lite, None, |_| {}).await;
    let b = get(&m, &format!("{s}(A).b()")).await;
    is(&b, "1010");
    let a = get(&m, &format!("{s}(A).a()")).await;
    is(&a, "2020");
    assert_eq!(a.inputs(), vec![b.receipt_hash()], "the input is the cell of sub/b");
    let plain = cell_of(&m, &s, "a").await;
    is(&plain, "2020");
    assert_eq!(plain.cell_id(), a.cell_id(), "the read is the cell sub/a");
    let pa = get(&m, &format!("{base}(A).a()")).await;
    is(&pa, "20");
    assert_ne!(pa.cell_id(), a.cell_id(), "P/a and S/a are different cells");
    let c = get(&m, &format!("{s}(A).c()")).await;
    is(&c, "2021");
    assert_eq!(c.inputs(), vec![a.receipt_hash()]);
    // a method that reads nothing overridden keeps the parent's cell and its receipt
    let none = get(&m, &format!("{s}(A).none()")).await;
    let pnone = get(&m, &format!("{base}(A).none()")).await;
    is(&none, "12");
    assert_eq!(none.cell_id(), pnone.cell_id());
    assert_eq!(none.v["receipt"], pnone.v["receipt"]);
    let r = ask(&m, &format!("/cell/{s}/none?sku=A")).await;
    assert_eq!(r.error(), Some("E_NAME_UNBOUND"), "inherited: not bound under the subclass: {}", r.text);
}

/// A read of another object's method is not replaced: `other` reads `base("Z").b()`; through the subclass it is the parent's
/// cell (6), not `sub("Z").b()` (1005).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_of_another_object_is_not_replaced() {
    let lite = Lite::new("cl-lb-other");
    let bh = base_world(&lite, json!({}));
    let s = shop("sub");
    publish(&lite, "sub.jsonl", &[class_over(&s, Some(&bh), vec![("b", b_plus_1000())], json!({}))], NOW).unwrap();
    let m = build_served(lite, None, |_| {}).await;
    let o = get(&m, &format!("{s}(A).other()")).await;
    is(&o, "6");
    let po = get(&m, &format!("{}(A).other()", shop("base"))).await;
    assert_eq!(o.cell_id(), po.cell_id(), "the parent's cell: nothing rebuilt");
}

/// `super.a()` follows the override: S's a = `super.a() + 1` is 2021 through `sub/super_a` = 2020 (old rule: 21); the copy's
/// input is `sub/b`. The names `super_a` is a method of S: a cell read by name answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn super_reads_the_parents_method_as_the_subclass_sees_it() {
    let lite = Lite::new("cl-lb-super");
    let bh = base_world(&lite, json!({}));
    let s = shop("sub");
    publish(
        &lite,
        "sub.jsonl",
        &[class_over(&s, Some(&bh), vec![("b", b_plus_1000()), ("a", formula("super.a() + 1"))], json!({}))],
        NOW,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let m = build_served(lite, None, |_| {}).await;
    let b = get(&m, &format!("{s}(A).b()")).await;
    let a = get(&m, &format!("{s}(A).a()")).await;
    is(&a, "2021");
    let sa = cell_of(&m, &s, "super_a").await;
    is(&sa, "2020");
    assert_eq!(a.inputs(), vec![sa.receipt_hash()], "S/a reads S/super_a");
    assert_eq!(sa.inputs(), vec![b.receipt_hash()], "S/super_a reads S/b");
    let pa = get(&m, &format!("{}(A).a()", shop("base"))).await;
    is(&pa, "20");
}

/// `super` on a stored method is the parent's cell by hash, no copy: `b = super.b() + 1000` is 1010 with the input the base's
/// recorded cell; there is no `super_b`. `super.none()` on a formula reading nothing overridden keeps the parent's cell:
/// `none = super.none() + 1` is 13, its input the base's `none` cell, and there is no `super_none`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn super_on_a_stored_method_and_on_one_reading_nothing_overridden() {
    let lite = Lite::new("cl-lb-super-kept");
    let bh = base_world(&lite, json!({}));
    let s = shop("sub");
    publish(
        &lite,
        "sub.jsonl",
        &[class_over(
            &s,
            Some(&bh),
            vec![("b", formula("super.b() + 1000")), ("none", formula("super.none() + 1"))],
            json!({}),
        )],
        NOW,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let m = build_served(lite, None, |_| {}).await;
    let pb = ask(&m, &format!("/cell/{}/b?sku=A", shop("base"))).await;
    let b = get(&m, &format!("{s}(A).b()")).await;
    is(&b, "1010");
    assert_eq!(b.inputs(), vec![pb.receipt_hash()], "the parent's recorded cell");
    let pn = get(&m, &format!("{}(A).none()", shop("base"))).await;
    let n = get(&m, &format!("{s}(A).none()")).await;
    is(&n, "13");
    // `none` reads k only, which S does not override: the parent's cell, which is the input
    assert_eq!(n.inputs(), vec![pn.receipt_hash()]);
    for copy in ["super_b", "super_none"] {
        let r = cell_of(&m, &s, copy).await;
        assert_eq!(r.error(), Some("E_NAME_UNBOUND"), "{copy}: {}", r.text);
    }
    // the rebuilt a still reads S/b
    let a = get(&m, &format!("{s}(A).a()")).await;
    is(&a, "2020");
}

/// Three levels: `sub3` of `sub` of `base`, `super` at both levels. sub: b 1010, a = super.a() + 1. sub3: b = sub/b + 1000
/// (2010), a = super.a() + 1. sub3 has `super_super_a` (base's a as sub3 sees it: 2010 * 2 = 4020), `super_a` (sub's a as sub3
/// sees it: 4021), a = 4022, and c (reads a) its own: 4023. A further subclass that overrides nothing inherits sub's cells.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_levels_with_super_at_both() {
    let lite = Lite::new("cl-lb-three");
    let bh = base_world(&lite, json!({}));
    let (s, t3, u) = (shop("sub"), shop("sub3"), shop("subu"));
    publish(
        &lite,
        "sub.jsonl",
        &[class_over(&s, Some(&bh), vec![("b", b_plus_1000()), ("a", formula("super.a() + 1"))], json!({}))],
        BEFORE_T,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let sh = class_hash(&lite, &s);
    let t_b = formula(&format!("{s}/b(sku: sku) + 1000"));
    publish(
        &lite,
        "sub3.jsonl",
        &[
            class_over(&t3, Some(&sh), vec![("b", t_b), ("a", formula("super.a() + 1"))], json!({})),
            class_over(&u, Some(&sh), vec![], json!({})),
        ],
        NOW,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let m = build_served(lite, None, |_| {}).await;
    let ss = cell_of(&m, &t3, "super_super_a").await;
    is(&ss, "4020");
    let sa = cell_of(&m, &t3, "super_a").await;
    is(&sa, "4021");
    assert_eq!(sa.inputs(), vec![ss.receipt_hash()]);
    let a = get(&m, &format!("{t3}(A).a()")).await;
    is(&a, "4022");
    assert_eq!(a.inputs(), vec![sa.receipt_hash()]);
    let c = get(&m, &format!("{t3}(A).c()")).await;
    is(&c, "4023");
    assert_eq!(c.inputs(), vec![a.receipt_hash()]);
    // the copies are not inherited: sub's super_a is not a method of the plain subclass, whose a is sub's cell
    let ua = get(&m, &format!("{u}(A).a()")).await;
    let sa_s = get(&m, &format!("{s}(A).a()")).await;
    is(&ua, "2021");
    assert_eq!(ua.cell_id(), sa_s.cell_id());
    let r = cell_of(&m, &u, "super_a").await;
    assert_eq!(r.error(), Some("E_NAME_UNBOUND"), "{}", r.text);
}

/// The receipts of S/a and S/super_a (and of a rebuilt c) verify with core's `verify`, the logic of the released verifiers:
/// signed, naming the subclass's cells, the inputs listed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_receipts_of_rebuilt_methods_verify() {
    let lite = Lite::new("cl-lb-verify");
    let bh = base_world(&lite, json!({}));
    let s = shop("sub");
    publish(
        &lite,
        "sub.jsonl",
        &[class_over(&s, Some(&bh), vec![("b", b_plus_1000()), ("a", formula("super.a() + 1"))], json!({}))],
        NOW,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let m = build_served(lite, None, |_| {}).await;
    let ks = keys(&m.lite);
    for (what, ans) in [
        ("S/a", get(&m, &format!("{s}(A).a()")).await),
        ("S/super_a", cell_of(&m, &s, "super_a").await),
        ("S/c", get(&m, &format!("{s}(A).c()")).await),
    ] {
        assert_eq!(ans.outcome(), "ok", "{what}: {}", ans.text);
        let bytes = serde_json::to_vec(&ans.v["receipt"]).unwrap();
        let r = datumesh_core::verify(&bytes, &ks, None, None);
        assert!(r.ok, "{what}: {:?}", r.error());
        assert!(ans.text.contains(&format!("{s}/")), "{what}: the receipt names the subclass's cell");
    }
}

/// `describe` of the class: a top-level `rebuilt_from` ({"a": base/a, ...}, 16.8), and the method entries gain no member
/// (released clients refuse an unknown member there). The parent's describe has none. A second publish of the same class
/// line changes nothing and gives the same class hash.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn describe_names_where_a_rebuilt_method_came_from() {
    let lite = Lite::new("cl-lb-describe");
    let bh = base_world(&lite, json!({}));
    let (base, s) = (shop("base"), shop("sub"));
    let line = class_over(&s, Some(&bh), vec![("b", b_plus_1000()), ("a", formula("super.a() + 1"))], json!({}));
    publish(&lite, "sub.jsonl", &[line.clone()], NOW).unwrap();
    let hash1 = class_hash(&lite, &s);
    let snap = snapshot(&lite);
    let again = publish(&lite, "sub.jsonl", &[line], NOW).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(again.functions, 0, "{again:?}");
    assert_eq!(snapshot(&lite), snap, "defining S twice: the same hashes, nothing new");
    assert_eq!(class_hash(&lite, &s), hash1);
    let m = build_served(lite, None, |_| {}).await;
    let d = ask(&m, &describe_path(&s)).await;
    assert_eq!(d.status, 200, "{}", d.text);
    let rf = &d.v["rebuilt_from"];
    assert_eq!(rf["super_a"], json!(format!("{base}/a")), "{}", d.text);
    for m in ["c", "none"] {
        // c reads a, which S writes: rebuilt (it reads S/a); none reads nothing overridden: absent
        let _ = m;
    }
    assert_eq!(rf["c"], json!(format!("{base}/c")));
    assert!(rf.get("none").is_none() && rf.get("a").is_none() && rf.get("b").is_none(), "{rf}");
    // method entries: the same members for a rebuilt method as for a method the parent holds
    let methods = d.v["methods"].as_object().expect("methods");
    let members = |e: &Value| -> Vec<String> { e.as_object().unwrap().keys().cloned().collect() };
    assert_eq!(members(&methods["c"]), members(&methods["none"]), "no `from` or any other member on a method entry");
    let pd = ask(&m, &describe_path(&base)).await;
    assert!(pd.v.get("rebuilt_from").is_none(), "{}", pd.text);
}

// ---------------------------------------------------------------------------------------------------------------------
// Refusals at define (the file is refused at the class line; nothing is written)

fn refused(lite: &Lite, line: String) -> (usize, String) {
    let before = snapshot(lite);
    let e = publish(lite, "bad.jsonl", &[line], NOW).err().expect("refused");
    assert_eq!(snapshot(lite), before, "nothing is written: {e}");
    (e.line, e.detail)
}

/// A circle: sub's `b` reads `a` (this.a()), the parent's `a` reads `b`. `E_CLASS_METHOD` naming the methods.
#[test]
fn a_circle_is_refused_with_the_methods_named() {
    let lite = Lite::new("cl-lb-circle");
    let bh = base_world(&lite, json!({}));
    let (line, why) =
        refused(&lite, class_over(&shop("sub"), Some(&bh), vec![("b", formula("this.a() + 1"))], json!({})));
    assert_eq!(line, 1);
    assert!(why.contains("E_CLASS_METHOD"), "{why}");
    let words: Vec<&str> = why.split(|c: char| !(c.is_alphanumeric() || c == '_')).collect();
    assert!(words.contains(&"a") && words.contains(&"b"), "the circle's methods are named: {why}");
}

/// A method name beginning `super_` is refused as written (`E_CLASS_MEMBER`), in a class with a parent and in one without.
#[test]
fn a_reserved_name_is_refused() {
    let lite = Lite::new("cl-lb-reserved");
    let bh = base_world(&lite, json!({}));
    let (_, why) = refused(&lite, class_over(&shop("sub"), Some(&bh), vec![("super_a", formula("1"))], json!({})));
    assert!(why.contains("E_CLASS_MEMBER"), "{why}");
    let (_, why) = refused(&lite, class_over(&shop("solo"), None, vec![("super_x", stored())], json!({})));
    assert!(why.contains("E_CLASS_MEMBER"), "{why}");
}

/// A final parent: `b` is open and `a` is not, so the rebuilt `a` is an override of a method that is not open:
/// `E_CLASS_FINAL`, naming `a` and `b`. Opening `a`, `c` (reads a) and `b` lets it through.
#[test]
fn a_final_parent_refuses_a_rebuilt_method_that_is_not_open() {
    let lite = Lite::new("cl-lb-final");
    let bh = base_world(&lite, json!({"final": true, "open": ["b"]}));
    let s = shop("sub");
    let (_, why) = refused(&lite, class_over(&s, Some(&bh), vec![("b", b_plus_1000())], json!({})));
    assert!(why.contains("E_CLASS_FINAL"), "{why}");
    let words: Vec<&str> = why.split(|c: char| !(c.is_alphanumeric() || c == '_')).collect();
    assert!(words.contains(&"a") && words.contains(&"b"), "{why}");
    // opened: accepted (the parent is defined again with a wider open list)
    let lite = Lite::new("cl-lb-final-open");
    let bh = base_world(&lite, json!({"final": true, "open": ["a", "b", "c"]}));
    publish(&lite, "sub.jsonl", &[class_over(&s, Some(&bh), vec![("b", b_plus_1000())], json!({}))], NOW)
        .unwrap_or_else(|e| panic!("a, b and c open: {e}"));
}

/// A subclass that overrides nothing any formula reads rebuilds nothing: no `rebuilt_from`, no new function, the parent's
/// hashes in the class (guard on the "unchanged" rule; passes today).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_subclass_without_an_override_of_a_read_method_rebuilds_nothing() {
    let lite = Lite::new("cl-lb-nothing");
    let bh = base_world(&lite, json!({}));
    let (base, s) = (shop("base"), shop("sub"));
    publish(&lite, "sub.jsonl", &[class_over(&s, Some(&bh), vec![("extra", formula("1"))], json!({}))], NOW).unwrap();
    let d = lite.store.resolve_class_binding(&s, END).unwrap().expect("bound");
    let _ = d;
    let m = build_served(lite, None, |_| {}).await;
    let a = get(&m, &format!("{s}(A).a()")).await;
    is(&a, "20");
    assert_eq!(a.cell_id(), get(&m, &format!("{base}(A).a()")).await.cell_id());
    let sd = ask(&m, &describe_path(&s)).await;
    assert!(sd.v.get("rebuilt_from").is_none(), "{}", sd.text);
}

/// A parent's recursive method written with its full name: `fact(n) = if n <= 1 then this.b() else n * base/fact(sku: sku,
/// n: n - 1)`. With `b` overridden (1010), `sub(A).fact(3)` is 3 * 2 * 1010 = 6060, every step's cell is `sub/fact` (the
/// self-read is replaced by `sub/fact`, and is not the refused circle); nothing overridden: the parent's cell stays.
/// (Today a method that reads itself is refused at define; the parent's line needs that to be accepted.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recursive_method_follows_the_override_at_every_step() {
    let fact_sig = json!({"args": {"n": {"type": "number", "unit": "1", "valid": false}, "sku": {"type": "string", "valid": false}},
        "order": ["sku", "n"], "returns": {"type": "number", "unit": "1"}});
    let (base, s, s0) = (shop("base"), shop("sub"), shop("plain"));
    let src = format!("if n <= 1 then this.b() else n * {base}/fact(sku: sku, n: n - 1)");
    let lite = Lite::new("cl-lb-fact");
    let line = class_over(
        &base,
        None,
        vec![("b", stored()), ("fact", json!({"formula": src, "signature": fact_sig}))],
        json!({}),
    );
    publish(&lite, "base.jsonl", &[line, cell("b", "A", "10")], BASE_T).unwrap_or_else(|e| panic!("a self-read: {e}"));
    let bh = class_hash(&lite, &base);
    publish(
        &lite,
        "sub.jsonl",
        &[
            class_over(&s, Some(&bh), vec![("b", b_plus_1000())], json!({})),
            class_over(&s0, Some(&bh), vec![("extra", formula("1"))], json!({})),
        ],
        NOW,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let m = build_served(lite, None, |_| {}).await;
    let f = get(&m, &format!("{s}(A).fact(3)")).await;
    is(&f, "6060");
    let own = ask(&m, &format!("/cell/{s}/fact?n=3&sku=A")).await;
    assert_eq!(own.cell_id(), f.cell_id(), "the cell is sub/fact");
    // every step is sub/fact: n = 2 is the one input, and its input is n = 1, whose input is sub/b
    let f2 = ask(&m, &format!("/cell/{s}/fact?n=2&sku=A")).await;
    assert_eq!(f.inputs(), vec![f2.receipt_hash()]);
    let f1 = ask(&m, &format!("/cell/{s}/fact?n=1&sku=A")).await;
    assert_eq!(f2.inputs(), vec![f1.receipt_hash()]);
    let b = get(&m, &format!("{s}(A).b()")).await;
    assert_eq!(f1.inputs(), vec![b.receipt_hash()]);
    // the parent's own is 3 * 2 * 10 = 60, and a subclass overriding nothing read keeps the parent's cell
    let pf = get(&m, &format!("{base}(A).fact(3)")).await;
    is(&pf, "60");
    let kept = get(&m, &format!("{s0}(A).fact(3)")).await;
    assert_eq!(kept.cell_id(), pf.cell_id());
    assert_eq!(kept.v["receipt"], pf.v["receipt"]);
}
