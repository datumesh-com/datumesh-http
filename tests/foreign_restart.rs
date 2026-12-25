//! A figure whose way has moved to a cell of ANOTHER mesh, with a NEW mesh over the store (a restart; a second instance on one
//! database). Same world as `foreign_new_way.rs` (see its head). These need the commit about restarts (branch
//! restart-knows-foreign, the owner decides on it): red without it, by reading; case 11 only prints. NOT compiled or run by me.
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

/// 7. A RESTARTED mesh A (a new Mesh over the same store) asks `top` after c changed, and a figure that cites c plainly too: the
/// new value. (Expected red today: after a start the mesh does not know that it holds foreign cells.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_7_a_restarted_mesh_sees_the_change() {
    let (mut a, b) = world().await;
    a.formula(&format!("{A}/top"), &format!(r#"if {A}/a(k: k) = 1 then {A}/b(k: k) else {B}/c(k: k)"#), NUM);
    a.formula(&format!("{A}/plain"), &format!("{B}/c(k: k) * 1"), NUM);
    put_a(&a, "a", "2", TX1);
    put_a(&a, "b", "10", TX1);
    put_b(&b, "c", "10", TX1);
    assert_eq!(value(&a, "top", "").await.0, "10");
    assert_eq!(value(&a, "plain", "").await.0, "10");
    put_b(&b, "c", "99", TX3);
    a.stop().await;
    let b_base = b.base.clone();
    let a2 = Node::start_on_store(
        Setup { host: A.into(), key: a.key.clone(), listen: "127.0.0.1:0".into(), db: Some(a.db.clone()) },
        a.store.clone(),
        |c| {
            c.peers.insert(B.into(), b_base.clone());
            c.ttl.current = Duration::from_secs(1);
            c.ttl.binding = Duration::from_secs(1);
        },
        |x| x,
    )
    .await;
    after_the_lifetime().await;
    assert_eq!(value(&a2, "plain", "").await.0, "99", "a figure that cites c plainly");
    assert_eq!(value(&a2, "top", "").await.0, "99", "the figure whose way moved");
}

/// 10. Two mesh A instances on one database: `top` asked at the first (the receipt kept, citing a and b), c changes on B, asked at
/// the second: the new value.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_10_two_instances_of_a_on_one_database() {
    let (a, b) = world().await;
    a.formula(&format!("{A}/top"), &format!(r#"if {A}/a(k: k) = 1 then {A}/b(k: k) else {B}/c(k: k)"#), NUM);
    put_a(&a, "a", "1", TX1);
    put_a(&a, "b", "10", TX1);
    put_b(&b, "c", "10", TX1);
    assert_eq!(value(&a, "top", "").await.0, "10");
    put_a(&a, "a", "2", TX2);
    assert_eq!(value(&a, "top", "").await.0, "10");
    put_b(&b, "c", "99", TX3);
    let b_base = b.base.clone();
    let a2 = Node::start_on_store(
        Setup { host: A.into(), key: a.key.clone(), listen: "127.0.0.1:0".into(), db: Some(a.db.clone()) },
        a.store.clone(),
        |c| {
            c.peers.insert(B.into(), b_base.clone());
            c.ttl.current = Duration::from_secs(1);
            c.ttl.binding = Duration::from_secs(1);
        },
        |x| x,
    )
    .await;
    after_the_lifetime().await;
    assert_eq!(value(&a2, "top", "").await.0, "99", "asked at the other instance");
}

/// 11. Restarted A with B stopped: only PRINTED (the coordinator wants to see it), compared with nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_11_restarted_a_with_b_stopped_prints_the_outcome() {
    let (mut a, mut b) = world().await;
    a.formula(&format!("{A}/top"), &format!("if {A}/a(k: k) = 1 then {A}/b(k: k) else {B}/c(k: k)"), NUM);
    put_a(&a, "a", "2", TX1);
    put_a(&a, "b", "10", TX1);
    put_b(&b, "c", "10", TX1);
    assert_eq!(value(&a, "top", "").await.0, "10");
    a.stop().await;
    b.stop().await;
    let b_base = b.base.clone();
    let a2 = Node::start_on_store(
        Setup { host: A.into(), key: a.key.clone(), listen: "127.0.0.1:0".into(), db: Some(a.db.clone()) },
        a.store.clone(),
        |c| {
            c.peers.insert(B.into(), b_base.clone());
            c.ttl.current = Duration::from_secs(1);
            c.ttl.binding = Duration::from_secs(1);
        },
        |x| x,
    )
    .await;
    after_the_lifetime().await;
    let r = a2.get(&format!("/cell/{A}/top?k=x")).await;
    eprintln!("case 11: restarted A, B stopped: status {} outcome {} body {}", r.status, r.outcome(), r.text());
}
