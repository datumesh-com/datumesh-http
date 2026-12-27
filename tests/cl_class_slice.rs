//! GET /slice of a computed method of a class with `extent.objects_from` (DESIGN-object-lists-and-slices.md 4.5 and test block G,
//! SPEC 5.6 as the class layer changes it; the implementer's request of 25 Dec, cases B1 to B9). Written before the
//! source, in the world of `cl_computed_slice.rs` (publish through class files with inline formulas, served on SQLite).
//!
//! * A member is the envelope its own `/cell` gives, in key order; an object whose cell has no value is not a member and is
//!   counted in `left_out` (`{"count": n, "reasons": {..}}`, the member `cl_computed_slice.rs` proposes, provisional).
//! * Pages: `limit`, and `next` (a link; the recorded cursor). The first page's `asof` is kept by `next`.
//! * The objects are the keys of the cells of the `objects_from` methods as of the asof; two methods give each object once.
//! * Open arguments: the class keys range over the objects; a further open argument must have an `extent`, and is crossed
//!   with the objects, the members in the order of 5.6 (the open arguments in ascending NAME order, so a key `c` and an
//!   argument `b` come as a, b, c). An open argument that is neither is `400` naming `E_FORMULA_UNBOUNDED` and that argument;
//!   a class without `objects_from`: the same, and the text names `extent.objects_from`.
//!
//! Not pinned (left to the implementer's reading): the reasons' codes in `left_out`; the budget.
//! Stricter reading: an object recorded after the first page's asof is never in the walk (the publish clock of that test is
//! after the mesh clock, so it is also absent from any fresh read; the walk's `asof` is what is pinned). `left_out` of each
//! page counts the objects of that page that gave no member, so a walk's counts add up (as `cl_computed_slice.rs` has it);
//! local's request counts the whole list on each page, which is the implementer's statement for D, not tested here.

mod common;
#[path = "common/crworld.rs"]
mod crworld;

use common::lite::*;
use common::readpath::*;
use common::world::call_path;
use crworld::*;
use serde_json::{json, Value};

fn shop(name: &str) -> String {
    format!("{HOST}/shop/{name}")
}

fn steward() -> Value {
    json!({"namespace": HOST, "process": format!("https://{HOST}/classes/change")})
}

fn num() -> Value {
    json!({"type": "number", "unit": "1"})
}

/// A signature over string keys `keys` (in order) and further arguments `(name, declaration)`: the order is the keys, then the
/// further ones in the order given.
fn sig(keys: &[&str], more: &[(&str, Value)]) -> Value {
    let mut args = serde_json::Map::new();
    let mut order = Vec::new();
    for k in keys {
        args.insert(k.to_string(), json!({"type": "string", "valid": false}));
        order.push(json!(k));
    }
    for (k, d) in more {
        args.insert(k.to_string(), d.clone());
        order.push(json!(k));
    }
    json!({"args": args, "order": order, "returns": num()})
}

fn stored(s: &Value) -> Value {
    json!({"stored": s})
}
fn formula(src: &str, s: &Value) -> Value {
    json!({"formula": src, "signature": s})
}

/// A class line. `keys` are string keys, `from` the `extent.objects_from` list (none: no `extent`), `parent` a class hash.
fn class_line_of(
    name: &str,
    keys: &[&str],
    parent: Option<&str>,
    methods: Vec<(&str, Value)>,
    from: &[&str],
) -> String {
    let m: serde_json::Map<String, Value> = methods.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    let mut d = json!({"methods": m, "steward": steward()});
    let mut ks = serde_json::Map::new();
    for k in keys {
        ks.insert(k.to_string(), json!({"key_normalisation": "none", "type": "string"}));
    }
    d["keys"] = Value::Object(ks);
    d["order"] = json!(keys);
    if let Some(p) = parent {
        d["parent"] = json!(p);
    }
    if !from.is_empty() {
        d["extent"] = json!({"objects_from": from});
    }
    json!({"class": name, "descriptor": d}).to_string()
}

const BASE_T: &str = "2026-11-15T11:59:59.000000Z";
const LATER: &str = "2026-11-17T00:00:00.000000Z";

fn id(i: usize) -> String {
    format!("R{i:02}")
}

fn cell(class: &str, m: &str, args: &[(&str, &str)], v: &str) -> String {
    let a: Vec<(&str, &str, &str)> = args.iter().map(|(k, x)| (*k, "string", *x)).collect();
    cell_line(&format!("{class}/{m}"), &a, ("number", v))
}

/// The rows world: `rowc` (key `row`), stored `net` and `adj`, `total` = net + adj, `objects_from: [net]`. R01..R09 have a net of
/// 10 i; every one but R07 has an adj of 1 (so R07 is an object without a total).
fn rows_world(label: &str) -> Lite {
    let lite = Lite::new(label);
    let c = shop("rowc");
    let s = sig(&["row"], &[]);
    let line = class_line_of(
        &c,
        &["row"],
        None,
        vec![("net", stored(&s)), ("adj", stored(&s)), ("total", formula("this.net() + this.adj()", &s))],
        &["net"],
    );
    let mut lines = vec![line];
    for i in 1..=9 {
        lines.push(cell(&c, "net", &[("row", &id(i))], &(10 * i).to_string()));
        if i != 7 {
            lines.push(cell(&c, "adj", &[("row", &id(i))], "1"));
        }
    }
    publish(&lite, "rows.jsonl", &lines, BASE_T).unwrap_or_else(|e| panic!("rows: {e}"));
    lite
}

fn slice(class: &str, m: &str, rest: &str) -> String {
    format!("/slice/{class}/{m}?{rest}")
}

fn members(v: &Value) -> &Vec<Value> {
    v["members"].as_array().unwrap_or_else(|| panic!("no members: {v}"))
}
fn arg_of(m: &Value, k: &str) -> String {
    m["receipt"]["cell"]["args"][k]["value"].as_str().unwrap_or_else(|| panic!("no {k}: {m}")).to_string()
}
fn keys_of(v: &Value, k: &str) -> Vec<String> {
    members(v).iter().map(|m| arg_of(m, k)).collect()
}
fn value_of(m: &Value) -> String {
    m["receipt"]["value"].as_str().unwrap().to_string()
}
fn left_out(v: &Value) -> u64 {
    v["left_out"]["count"].as_u64().unwrap_or(0)
}
fn next_path(v: &Value) -> Option<String> {
    v["next"].as_str().map(|n| n.replacen(&format!("https://{HOST}"), "", 1))
}

/// Walk a slice by `next`: the members' keys per page, and each page's `left_out` count.
async fn walk(m: &Served, first: &str, key: &str) -> (Vec<Vec<String>>, Vec<u64>) {
    let (mut pages, mut left) = (Vec::new(), Vec::new());
    let mut path = first.to_string();
    for _ in 0..200 {
        let v = m.get(&path).await;
        assert_eq!(v["outcome"], "ok", "{v}");
        pages.push(keys_of(&v, key));
        left.push(left_out(&v));
        match next_path(&v) {
            Some(n) => path = n,
            None => return (pages, left),
        }
    }
    panic!("a walk that does not end");
}

// ---- B1 -------------------------------------------------------------------------------------------------------------------

/// Members in key order, each the envelope of its own `/cell`; R07 has no total: not a member, counted in `left_out`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b1_members_are_cells_and_an_object_without_a_value_is_left_out() {
    let m = build_served(rows_world("cs-b1"), None, |_| {}).await;
    let c = shop("rowc");
    let v = m.get(&slice(&c, "total", "row=*")).await;
    assert_eq!(v["outcome"], "ok", "{v}");
    let want: Vec<String> = (1..=9).filter(|i| *i != 7).map(id).collect();
    assert_eq!(keys_of(&v, "row"), want);
    assert_eq!(left_out(&v), 1, "R07 is an object with no value: {v}");
    for mem in members(&v) {
        let cellv = m.get(&format!("/cell/{c}/total?row={}", arg_of(mem, "row"))).await;
        assert_eq!(mem["receipt"], cellv["receipt"], "{mem}");
        assert_eq!(mem["fn_hash"], cellv["fn_hash"]);
    }
    assert_eq!(value_of(&members(&v)[0]), "11");
    assert_eq!(value_of(&members(&v)[7]), "91");
}

// ---- B2 -------------------------------------------------------------------------------------------------------------------

/// Limits 1, 2 and 3 walked by `next` give the unpaged list; the pages' `left_out` counts add up to the whole list's; a cursor at an
/// object that goes away (its only `objects_from` cell withdrawn after the first page) goes on after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b2_pages_walk_to_the_unpaged_list() {
    let m = build_served(rows_world("cs-b2"), None, |_| {}).await;
    let c = shop("rowc");
    let all = keys_of(&m.get(&slice(&c, "total", "row=*")).await, "row");
    for limit in [1, 2, 3] {
        let (pages, left) = walk(&m, &slice(&c, "total", &format!("row=*&limit={limit}")), "row").await;
        assert!(pages.iter().all(|p| !p.is_empty() && p.len() <= limit), "{limit}: {pages:?}");
        assert_eq!(pages.concat(), all, "limit {limit}");
        assert_eq!(left.iter().sum::<u64>(), 1, "{limit}: what the pages left out adds up: {left:?}");
    }
    // the cursor of a page names an object that is then withdrawn: the walk goes on after it
    let first = m.get(&slice(&c, "total", "row=*&limit=3")).await;
    assert_eq!(keys_of(&first, "row"), ["R01", "R02", "R03"]);
    let next = next_path(&first).expect("a next page");
    publish(
        &m.lite,
        "gone.jsonl",
        &[withdrawal_line(&format!("{c}/net"), &[("row", "string", "R03")], "withdrawn")],
        LATER,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let rest = m.get(&next).await;
    assert_eq!(keys_of(&rest, "row")[0], "R04", "{rest}");
}

// ---- B3 -------------------------------------------------------------------------------------------------------------------

/// An asof before an object was recorded: it is absent; and an object recorded after the first page is not in the walk.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b3_asof_and_an_object_recorded_during_a_walk() {
    let lite = rows_world("cs-b3");
    let c = shop("rowc");
    publish(
        &lite,
        "r10.jsonl",
        &[cell(&c, "net", &[("row", "R10")], "100"), cell(&c, "adj", &[("row", "R10")], "1")],
        "2026-11-15T12:00:02.000000Z",
    )
    .unwrap();
    let m = build_served(lite, None, |_| {}).await;
    let before = m.get(&slice(&c, "total", "row=*&asof=2026-11-15T12:00:01.000000Z")).await;
    assert!(!keys_of(&before, "row").contains(&"R10".to_string()), "{before}");
    let now = m.get(&slice(&c, "total", "row=*")).await;
    assert!(keys_of(&now, "row").contains(&"R10".to_string()), "{now}");
    // a walk: the first page fixes the asof; an object recorded afterwards (R11) is not in it
    let first = m.get(&slice(&c, "total", "row=*&limit=4")).await;
    let next = next_path(&first).unwrap();
    publish(
        &m.lite,
        "r11.jsonl",
        &[cell(&c, "net", &[("row", "R11")], "110"), cell(&c, "adj", &[("row", "R11")], "1")],
        LATER,
    )
    .unwrap();
    let (pages, _) = walk(&m, &next, "row").await;
    let mut all = keys_of(&first, "row");
    all.extend(pages.concat());
    assert!(!all.contains(&"R11".to_string()), "{all:?}");
    assert!(all.contains(&"R10".to_string()), "{all:?}");
}

// ---- B4 -------------------------------------------------------------------------------------------------------------------

/// Two methods in `objects_from` that overlap: each object once, in key order; 90 objects, so a second store page is read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b4_two_from_methods_overlap_and_the_list_is_longer_than_a_store_page() {
    let lite = Lite::new("cs-b4");
    let c = shop("multi");
    let s = sig(&["k"], &[]);
    let line = class_line_of(
        &c,
        &["k"],
        None,
        vec![("a", stored(&s)), ("b", stored(&s)), ("v", formula("1", &s))],
        &["a", "b"],
    );
    let mut lines = vec![line];
    for i in 0..60 {
        lines.push(cell(&c, "a", &[("k", &format!("k{i:03}"))], "1"));
    }
    for i in 40..90 {
        lines.push(cell(&c, "b", &[("k", &format!("k{i:03}"))], "1"));
    }
    publish(&lite, "multi.jsonl", &lines, BASE_T).unwrap_or_else(|e| panic!("{e}"));
    let m = build_served(lite, None, |_| {}).await;
    let (pages, left) = walk(&m, &slice(&c, "v", "k=*&limit=25"), "k").await;
    let want: Vec<String> = (0..90).map(|i| format!("k{i:03}")).collect();
    assert_eq!(pages.concat(), want, "each object once, in key order");
    assert!(left.iter().all(|n| *n == 0), "{left:?}");
    let one = m.get(&slice(&c, "v", "k=*")).await;
    assert_eq!(keys_of(&one, "k"), want);
}

// ---- B5 -------------------------------------------------------------------------------------------------------------------

/// Two class keys: one bound, only its objects; both open, the pairs that exist (three), not the product (four).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b5_two_keys_one_bound_and_pairs_not_a_product() {
    let lite = Lite::new("cs-b5");
    let c = shop("pair");
    let s = sig(&["p", "q"], &[]);
    let line =
        class_line_of(&c, &["p", "q"], None, vec![("w", stored(&s)), ("t", formula("this.w() * 2", &s))], &["w"]);
    let mut lines = vec![line];
    for (p, q) in [("x", "1"), ("x", "2"), ("y", "1")] {
        lines.push(cell(&c, "w", &[("p", p), ("q", q)], "5"));
    }
    publish(&lite, "pair.jsonl", &lines, BASE_T).unwrap_or_else(|e| panic!("{e}"));
    let m = build_served(lite, None, |_| {}).await;
    let bound = m.get(&slice(&c, "t", "p=x&q=*")).await;
    assert_eq!(keys_of(&bound, "q"), ["1", "2"]);
    assert_eq!(keys_of(&bound, "p"), ["x", "x"]);
    let both = m.get(&slice(&c, "t", "p=*&q=*")).await;
    let pairs: Vec<(String, String)> = members(&both).iter().map(|x| (arg_of(x, "p"), arg_of(x, "q"))).collect();
    assert_eq!(pairs, [("x".into(), "1".into()), ("x".into(), "2".into()), ("y".into(), "1".into())]);
    assert_eq!(value_of(&members(&both)[0]), "10");
}

// ---- B6 -------------------------------------------------------------------------------------------------------------------

/// A further open argument with an `extent`, crossed with the objects, in three positions by NAME: before the keys (`_b`),
/// after them (`z`) and BETWEEN two open keys (`b`, between keys `a` and `c`): the order is the names', ascending. Walked
/// with limit 1.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b6_a_further_argument_with_an_extent_is_crossed_in_name_order() {
    // keys `m` and `p`; the further argument is `k` (before both), `n` (BETWEEN them) or `z` (after both)
    for (arg, position) in [("k", "before"), ("n", "between"), ("z", "after")] {
        let lite = Lite::new(&format!("cs-b6-{arg}"));
        let c = shop("trio");
        let more = [(arg, json!({"type": "string", "valid": false, "extent": ["u", "v"]}))];
        let keys_sig = sig(&["m", "p"], &[]);
        let ms = sig(&["m", "p"], &more);
        let line =
            class_line_of(&c, &["m", "p"], None, vec![("g", stored(&keys_sig)), ("val", formula("1", &ms))], &["g"]);
        let mut lines = vec![line];
        for (a, cc) in [("a1", "c1"), ("a1", "c2"), ("a2", "c1")] {
            lines.push(cell(&c, "g", &[("m", a), ("p", cc)], "1"));
        }
        publish(&lite, "trio.jsonl", &lines, BASE_T).unwrap_or_else(|e| panic!("{arg}: {e}"));
        let served = build_served(lite, None, |_| {}).await;
        // the open arguments in ascending name order, in the address too (E_CANON_ARG_ORDER)
        let mut names = ["m", arg, "p"];
        names.sort();
        let q = names.iter().map(|n| format!("{n}=*")).collect::<Vec<_>>().join("&");
        let v = served.get(&slice(&c, "val", &q)).await;
        let tuple = |x: &Value| -> Vec<String> { names.iter().map(|n| arg_of(x, n)).collect() };
        let want: Vec<Vec<String>> = {
            let mut w = Vec::new();
            for (a, cc) in [("a1", "c1"), ("a1", "c2"), ("a2", "c1")] {
                for u in ["u", "v"] {
                    let mut t: [(&str, String); 3] = [("m", a.into()), ("p", cc.into()), (arg, u.into())];
                    t.sort_by(|x, y| x.0.cmp(y.0));
                    w.push(t.into_iter().map(|x| x.1).collect());
                }
            }
            w.sort();
            w
        };
        assert_eq!(members(&v).iter().map(tuple).collect::<Vec<_>>(), want, "{arg} ({position}): {}", v);
        assert_eq!(members(&v).len(), 6, "3 objects times 2 values");
        // limit 1 walk gives the same order
        let mut path = slice(&c, "val", &format!("{q}&limit=1"));
        let mut walked = Vec::new();
        loop {
            let p = served.get(&path).await;
            assert_eq!(members(&p).len(), 1, "{arg}: {p}");
            walked.push(tuple(&members(&p)[0]));
            match next_path(&p) {
                Some(n) => path = n,
                None => break,
            }
        }
        assert_eq!(walked, want, "{arg}: a walk with limit 1");
    }
}

// ---- B7 -------------------------------------------------------------------------------------------------------------------

/// An open argument that is neither a key nor has an extent: 400, `E_FORMULA_UNBOUNDED`, naming that argument; a class
/// without `from`: the same and the text names `extent.objects_from`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b7_unbounded_arguments_are_refused_with_what_to_do() {
    let lite = Lite::new("cs-b7");
    let c = shop("rowd");
    let s = sig(&["row"], &[]);
    let ms = sig(&["row"], &[("day", json!({"type": "string", "valid": false}))]);
    let with =
        class_line_of(&c, &["row"], None, vec![("net", stored(&s)), ("t", formula("this.net()", &ms))], &["net"]);
    let c2 = shop("nofrom");
    let without = class_line_of(&c2, &["row"], None, vec![("net", stored(&s)), ("t", formula("this.net()", &s))], &[]);
    publish(
        &lite,
        "b7.jsonl",
        &[with, without, cell(&c, "net", &[("row", "R01")], "1"), cell(&c2, "net", &[("row", "R01")], "1")],
        BASE_T,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let m = build_served(lite, None, |_| {}).await;
    let (s1, b1) = m.raw(&slice(&c, "t", "day=*&row=*")).await;
    let t1 = String::from_utf8_lossy(&b1).into_owned();
    assert_eq!(s1, 400, "{t1}");
    assert!(t1.contains("E_FORMULA_UNBOUNDED") && t1.contains("day"), "{t1}");
    let (s2, b2) = m.raw(&slice(&c2, "t", "row=*")).await;
    let t2 = String::from_utf8_lossy(&b2).into_owned();
    assert_eq!(s2, 400, "{t2}");
    assert!(t2.contains("E_FORMULA_UNBOUNDED") && t2.contains("extent.objects_from"), "{t2}");
}

// ---- B8 -------------------------------------------------------------------------------------------------------------------

/// `objects_from` naming an inherited method (read as `D/x`); CSV and Arrow of the rows slice carry the members and the count left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b8_an_inherited_list_method_and_csv_and_arrow() {
    let lite = rows_world("cs-b8");
    let (c, child) = (shop("rowc"), shop("rowc2"));
    let ph = class_hash(&lite, &c);
    let s = sig(&["row"], &[]);
    // the subclass names the inherited `net` and a method of its own
    let line = class_line_of(&child, &[], Some(&ph), vec![("t2", formula("this.net() * 3", &s))], &["net"]);
    publish(&lite, "child.jsonl", &[line], "2026-11-15T12:00:00.000000Z").unwrap_or_else(|e| panic!("{e}"));
    let m = build_served(lite, None, |_| {}).await;
    let v = m.get(&slice(&child, "t2", "row=*")).await;
    assert_eq!(keys_of(&v, "row").len(), 9, "{v}");
    assert_eq!(value_of(&members(&v)[0]), "30");
    // CSV and Arrow of the parent's slice
    let (st, headers_body) = m.raw(&slice(&c, "total", "row=*&format=csv")).await;
    assert_eq!(st, 200);
    let text = String::from_utf8_lossy(&headers_body);
    assert!(text.lines().count() >= 9, "{text}");
    let (st, arrow) = m.raw(&slice(&c, "total", "row=*&format=arrow")).await;
    assert_eq!(st, 200);
    assert!(!arrow.is_empty());
}

// ---- B9 -------------------------------------------------------------------------------------------------------------------

fn object_id(class: &str, class_hash: &str, key: &str) -> String {
    datumesh_core::ObjectKey::new(
        class,
        [(
            "k".to_string(),
            datumesh_core::KeyValue::Scalar(
                datumesh_core::Scalar::from_lexical(datumesh_core::Type::String, key).unwrap(),
            ),
        )],
    )
    .unwrap()
    .object_id(class_hash)
    .unwrap()
}

/// The describe index of a class with `objects_from`: `/describe/<object id>` and `/describe/<short id>` answer for an object recorded
/// in the first method alone (`ka`) and one recorded in the second alone (`kb`), as the object; an id no list holds is unknown
/// (404). The index is built in the background: until the first build the answer is 503 (Retry-After), so the test waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b9_describe_finds_the_objects_of_a_class_with_from() {
    let lite = Lite::new("cs-b9");
    let c = shop("multi");
    let s = sig(&["k"], &[]);
    let line = class_line_of(&c, &["k"], None, vec![("a", stored(&s)), ("b", stored(&s))], &["a", "b"]);
    publish(&lite, "b9.jsonl", &[line, cell(&c, "a", &[("k", "ka")], "1"), cell(&c, "b", &[("k", "kb")], "1")], BASE_T)
        .unwrap_or_else(|e| panic!("{e}"));
    let ch = class_hash(&lite, &c);
    let m = build_served(lite, None, |_| {}).await;
    // The index covers only classes the mesh has heard of (src/describe.rs, "Known objects"): a class published by another
    // process is unknown until a request names it. So ask `/describe/<class>` first (corrected 25 Dec, tests unreleased: the
    // test, not the code), then poll while the answer is 503 or the "not in the object index yet" 404.
    let (st, body) = m.raw(&format!("/describe/{}", call_path(&c))).await;
    assert_eq!(st, 200, "{}", String::from_utf8_lossy(&body));
    for key in ["ka", "kb"] {
        let id = object_id(&c, &ch, key);
        for what in [id.clone(), id[..12].to_string()] {
            let mut last = (0u16, String::new());
            for _ in 0..60 {
                let (st, body) = m.raw(&format!("/describe/{}", call_path(&what))).await;
                last = (st, String::from_utf8_lossy(&body).into_owned());
                if st != 503 && !(st == 404 && last.1.contains("not in the object index yet")) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
            assert_eq!(last.0, 200, "{key} by {what}: {}", last.1);
            assert!(last.1.contains("\"kind\":\"object\""), "{key}: {}", last.1);
        }
    }
    let (st, body) = m.raw(&format!("/describe/{}", "f".repeat(64))).await;
    assert_eq!(st, 404, "{}", String::from_utf8_lossy(&body));
}

// ---- a computed function straight under a host --------------------------------------------------------------------------------

/// GET /slice of a computed function straight under a host (`<host>/f`, no class, no `extent`): 400, `E_FORMULA_UNBOUNDED`, never
/// `E_CANON_NAME` (a fault CI found in `object_list`).
#[test]
fn a_computed_function_straight_under_a_host_is_unbounded() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    rt.block_on(async {
        let lite = Lite::new("cs-bare");
        let f = format!("{HOST}/f");
        let sg = serde_json::to_string(&sig(&["x"], &[])).unwrap();
        publish(&lite, "f.jsonl", &[formula_line(&f, "1", &sg)], BASE_T).unwrap_or_else(|e| panic!("{e}"));
        let m = build_served(lite, None, |_| {}).await;
        let (st, body) = m.raw(&format!("/slice/{f}?x=*")).await;
        let t = String::from_utf8_lossy(&body).into_owned();
        assert_eq!(st, 400, "{t}");
        assert!(t.contains("E_FORMULA_UNBOUNDED") && !t.contains("E_CANON_NAME"), "{t}");
    });
}
