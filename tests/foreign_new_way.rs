//! A figure whose way has moved to a cell of ANOTHER mesh goes stale (two meshes as `cross_mesh.rs` builds them, PostgreSQL;
//! written before the source, NOT compiled or run by me). `top = if a = 1 then b else <B's cell c>`; a, b recorded on A, c on
//! B. With a 1, b 10, c 10, `top` is 10; a becomes 2: the value is equal, so the OLD receipt is kept, citing a and b; c
//! becomes 99 on B; after A's lifetime for current cells (`ttl.current`, here 1 s) `top` on A must be 99.
//! `Mesh::answer_target` asks `Foreign::refresh_deps`, which follows the inputs the RECEIPT cites, so it never looks at c.
//!
//! Expected with the published datumesh-engine 0.8.1, which does NOT have the repair (428b966): cases 1, 2, 4 and 5 RED until
//! Cargo points at a repaired engine (Cargo is left alone here); 3, 6, 8, 9 and 9b GREEN (they pin what must not change).
//! The cases that start a NEW mesh over the store (restart, second instance) are in `foreign_restart.rs`.
mod common;

use std::time::Duration;

use common::*;
use datumesh_core::json::Value;

const A: &str = "mesh-a.example";
const B: &str = "mesh-b.example";
const NUM: &str =
    r#"{"args":{"k":{"type":"string","valid":false}},"order":["k"],"returns":{"type":"number","unit":"1"}}"#;
const TX1: &str = "2026-03-02T09:00:00.000000Z";
const TX2: &str = "2026-03-03T09:00:00.000000Z";
const BETWEEN: &str = "2026-03-03T12:00:00.000000Z";
const TX3: &str = "2026-03-04T09:00:00.000000Z";

fn k() -> datumesh_core::Args {
    args(&[("k", s("x"))])
}

/// A and B: A reads B through `peers`; the lifetime of current cells is one second (`ttl.current`, `ttl.binding`).
async fn world() -> (Node, Node) {
    let b = Node::start(B, |_| {}).await;
    for f in ["c", "d"] {
        b.stored(&format!("{B}/{f}"), NUM);
    }
    let b_base = b.base.clone();
    let a = Node::start(A, |c| {
        c.peers.insert(B.into(), b_base.clone());
        c.ttl.current = Duration::from_secs(1);
        c.ttl.binding = Duration::from_secs(1);
    })
    .await;
    for f in ["a", "b"] {
        a.stored(&format!("{A}/{f}"), NUM);
    }
    for f in ["c", "d"] {
        let m = a.mesh.clone();
        let name = format!("{B}/{f}");
        tokio::task::spawn_blocking(move || m.foreign().ensure_name(&name).unwrap()).await.unwrap();
    }
    (a, b)
}

fn put_a(a: &Node, f: &str, v: &str, tx: &str) {
    a.put_value(&format!("{A}/{f}"), &k(), n(v), tx);
}

fn put_b(b: &Node, f: &str, v: &str, tx: &str) {
    b.put_value(&format!("{B}/{f}"), &k(), n(v), tx);
}

async fn value(a: &Node, f: &str, extra: &str) -> (String, Resp) {
    let r = a.get(&format!("/cell/{A}/{f}?k=x{extra}")).await;
    let v = r.json().get("receipt").and_then(|x| x.get("value")).and_then(Value::as_str).unwrap_or("").to_string();
    (v, r)
}

async fn after_the_lifetime() {
    tokio::time::sleep(Duration::from_millis(1300)).await;
}

/// 1. The story above: `top` is 99 after c changed on B and the lifetime is over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_1_a_figure_whose_way_moved_to_another_meshs_cell_follows_that_cell() {
    let (a, b) = world().await;
    a.formula(&format!("{A}/top"), &format!(r#"if {A}/a(k: k) = 1 then {A}/b(k: k) else {B}/c(k: k)"#), NUM);
    put_a(&a, "a", "1", TX1);
    put_a(&a, "b", "10", TX1);
    put_b(&b, "c", "10", TX1);
    assert_eq!(value(&a, "top", "").await.0, "10");
    put_a(&a, "a", "2", TX2);
    assert_eq!(value(&a, "top", "").await.0, "10", "a is 2 now: top reads c, 10: equal, the old receipt is kept");
    put_b(&b, "c", "99", TX3);
    after_the_lifetime().await;
    let (v, r) = value(&a, "top", "").await;
    assert_eq!(v, "99", "{}", r.text());
}

/// 2. A figure one and two levels above `top`, only the highest asked after the move.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_2_figures_above_it_follow_too() {
    let (a, b) = world().await;
    a.formula(&format!("{A}/top"), &format!(r#"if {A}/a(k: k) = 1 then {A}/b(k: k) else {B}/c(k: k)"#), NUM);
    a.formula(&format!("{A}/up1"), &format!("{A}/top(k: k) * 1"), NUM);
    a.formula(&format!("{A}/up2"), &format!("{A}/up1(k: k) + 0"), NUM);
    put_a(&a, "a", "1", TX1);
    put_a(&a, "b", "10", TX1);
    put_b(&b, "c", "10", TX1);
    assert_eq!(value(&a, "up2", "").await.0, "10");
    put_a(&a, "a", "2", TX2);
    assert_eq!(value(&a, "up2", "").await.0, "10");
    put_b(&b, "c", "99", TX3);
    after_the_lifetime().await;
    assert_eq!(value(&a, "up2", "").await.0, "99", "only the highest is asked");
}

/// 3. The way moves back to b, then c changes: b's value (B need not be asked).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_3_the_way_moves_back_to_b_and_c_changes() {
    let (a, b) = world().await;
    a.formula(&format!("{A}/top"), &format!(r#"if {A}/a(k: k) = 1 then {A}/b(k: k) else {B}/c(k: k)"#), NUM);
    put_a(&a, "a", "2", TX1);
    put_a(&a, "b", "10", TX1);
    put_b(&b, "c", "7", TX1);
    assert_eq!(value(&a, "top", "").await.0, "7");
    put_a(&a, "a", "1", TX2);
    assert_eq!(value(&a, "top", "").await.0, "10", "the way is b now");
    put_b(&b, "c", "99", TX3);
    after_the_lifetime().await;
    assert_eq!(value(&a, "top", "").await.0, "10", "c is not on the way: b's value");
}

/// 4. The way moves from c to B's other cell d (equal), then d changes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_4_the_way_moves_from_one_foreign_cell_to_another() {
    let (a, b) = world().await;
    a.formula(&format!("{A}/top2"), &format!(r#"if {A}/a(k: k) = 1 then {B}/c(k: k) else {B}/d(k: k)"#), NUM);
    put_a(&a, "a", "1", TX1);
    put_b(&b, "c", "10", TX1);
    put_b(&b, "d", "10", TX1);
    assert_eq!(value(&a, "top2", "").await.0, "10");
    put_a(&a, "a", "2", TX2);
    assert_eq!(value(&a, "top2", "").await.0, "10", "the way is d now: equal");
    put_b(&b, "d", "99", TX3);
    after_the_lifetime().await;
    assert_eq!(value(&a, "top2", "").await.0, "99");
}

/// 8. A named asof before c changed: the old value, asked twice (the same receipt).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_8_a_named_asof_before_the_change_keeps_the_old_value() {
    let (a, b) = world().await;
    a.formula(&format!("{A}/top"), &format!(r#"if {A}/a(k: k) = 1 then {A}/b(k: k) else {B}/c(k: k)"#), NUM);
    put_a(&a, "a", "2", TX1);
    put_a(&a, "b", "10", TX1);
    put_b(&b, "c", "10", TX1);
    put_b(&b, "c", "99", TX3);
    after_the_lifetime().await;
    let extra = format!("&asof={BETWEEN}");
    let (v1, r1) = value(&a, "top", &extra).await;
    let (v2, r2) = value(&a, "top", &extra).await;
    assert_eq!((v1.as_str(), v2.as_str()), ("10", "10"), "{}", r1.text());
    // A read as of a past time stores nothing on a mesh (store_past_reads is off, the guard of http 0.5.5), so each ask signs
    // anew: the receipts differ in `issued` and `sig` only. The claim is the same receipt apart from those two.
    let (p1, p2) = (r1.json(), r2.json());
    for field in
        ["asof", "tx", "inputs", "licence", "value", "type", "cell", "valid", "summary", "computed_by", "publisher"]
    {
        assert_eq!(
            p1.get("receipt").unwrap().get(field),
            p2.get("receipt").unwrap().get(field),
            "asked twice: `{field}` is the same"
        );
    }
    assert_eq!(value(&a, "top", "").await.0, "99", "and now: the new value");
}

/// 9. Nothing changed: a second ask within the lifetime gives the same receipt. (NOT counted: no requests to B are counted here.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_9_nothing_changed_the_second_ask_is_the_same_figure() {
    let (a, b) = world().await;
    a.formula(&format!("{A}/top"), &format!(r#"if {A}/a(k: k) = 1 then {A}/b(k: k) else {B}/c(k: k)"#), NUM);
    put_a(&a, "a", "2", TX1);
    put_a(&a, "b", "10", TX1);
    put_b(&b, "c", "10", TX1);
    let (_, r1) = value(&a, "top", "").await;
    let (_, r2) = value(&a, "top", "").await;
    assert_eq!(r1.json().get("receipt"), r2.json().get("receipt"));
}

fn fetches(text: &str) -> f64 {
    metric(text, "datumesh_peer_fetches_total")
}

async fn ask_tot(a: &Node) -> Resp {
    let path = format!("/cell/{A}/tot");
    a.get(&path).await
}

fn part_sig() -> String {
    r#"{"args":{"k":{"extent":["x","y"],"type":"string","valid":false}},"order":["k"],"returns":{"type":"number","unit":"1"}}"#
        .to_string()
}

/// 5. c inside a sum over a computed method's list (`part(k)` has its ids listed; its way moves to B's c for both ids).
/// Expected red today with the published engine (the receipt of `tot` cites a and b only). The extent syntax follows
/// `cl_computed_slice.rs`; whether `sum(part(k: *))` is accepted here is NOT checked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_5_a_sum_over_a_computed_method_follows_the_foreign_cell() {
    let (a, b) = world().await;
    a.formula(&format!("{A}/part"), &format!("if {A}/a(k: k) = 1 then {A}/b(k: k) else {B}/c(k: k)"), &part_sig());
    a.formula(
        &format!("{A}/tot"),
        &format!("sum({A}/part(k: *))"),
        r#"{"args":{},"order":[],"returns":{"type":"number","unit":"1"}}"#,
    );
    for id in ["x", "y"] {
        let kk = args(&[("k", s(id))]);
        a.put_value(&format!("{A}/a"), &kk, n("1"), TX1);
        a.put_value(&format!("{A}/b"), &kk, n("10"), TX1);
        b.put_value(&format!("{B}/c"), &kk, n("10"), TX1);
    }
    let r = ask_tot(&a).await;
    assert_eq!(
        r.json().get("receipt").and_then(|x| x.get("value")).and_then(Value::as_str),
        Some("20"),
        "{}",
        r.text()
    );
    for id in ["x", "y"] {
        a.put_value(&format!("{A}/a"), &args(&[("k", s(id))]), n("2"), TX2);
    }
    let r = ask_tot(&a).await;
    assert_eq!(r.json().get("receipt").and_then(|x| x.get("value")).and_then(Value::as_str), Some("20"));
    b.put_value(&format!("{B}/c"), &args(&[("k", s("y"))]), n("99"), TX3);
    after_the_lifetime().await;
    let r = ask_tot(&a).await;
    assert_eq!(
        r.json().get("receipt").and_then(|x| x.get("value")).and_then(Value::as_str),
        Some("109"),
        "{}",
        r.text()
    );
}

/// 6. B stopped after the move and the lifetime over: `top` and a figure that cites c plainly give the SAME outcome.
/// Compared with each other, no fixed code (`foreign_unreachable.rs`: a cell served before is `stale`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_6_b_unreachable_after_the_move_is_told_as_a_plain_citation_is() {
    let (a, mut b) = world().await;
    a.formula(&format!("{A}/top"), &format!("if {A}/a(k: k) = 1 then {A}/b(k: k) else {B}/c(k: k)"), NUM);
    a.formula(&format!("{A}/plain"), &format!("{B}/c(k: k) * 1"), NUM);
    put_a(&a, "a", "1", TX1);
    put_a(&a, "b", "10", TX1);
    put_b(&b, "c", "10", TX1);
    assert_eq!(value(&a, "top", "").await.0, "10");
    assert_eq!(value(&a, "plain", "").await.0, "10");
    put_a(&a, "a", "2", TX2);
    assert_eq!(value(&a, "top", "").await.0, "10");
    b.stop().await;
    after_the_lifetime().await;
    let (_, t) = value(&a, "top", "").await;
    let (_, p) = value(&a, "plain", "").await;
    assert_eq!(
        (t.status, t.outcome(), t.json().get("error").cloned()),
        (p.status, p.outcome(), p.json().get("error").cloned()),
        "top: {} / plain: {}",
        t.text(),
        p.text()
    );
}

/// 9b. Nothing changed: the counter of fetches to other meshes does not grow at the second ask within the lifetime.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_9b_no_request_to_b_at_the_second_ask_within_the_lifetime() {
    let (a, b) = world().await;
    a.formula(&format!("{A}/top"), &format!("if {A}/a(k: k) = 1 then {A}/b(k: k) else {B}/c(k: k)"), NUM);
    put_a(&a, "a", "2", TX1);
    put_a(&a, "b", "10", TX1);
    put_b(&b, "c", "10", TX1);
    assert_eq!(value(&a, "top", "").await.0, "10");
    let m1 = fetches(&a.get("/metrics").await.text());
    assert_eq!(value(&a, "top", "").await.0, "10");
    let m2 = fetches(&a.get("/metrics").await.text());
    assert_eq!(m1, m2, "a second ask within the lifetime reached another mesh");
}
