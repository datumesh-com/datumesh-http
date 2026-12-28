//! A mesh started again over a store that holds figures over ANOTHER mesh's cells (a restart; a second instance on one database).
//! Same world as `foreign_new_way.rs` (see its head). NOT compiled or run by me.
//!
//! What is fixed: after a start held figures over another mesh's cells are looked at again, as in a mesh that goes on running. The last
//! look at a cell is known to the running process alone, so after a start it is taken to be the moment the cell's latest version was
//! RECORDED here (the store's `recorded`): within its time to live from then the figure is `ok`; after that the other mesh is asked, and
//! when it cannot be reached the figure is `stale` with an age, which may be higher than the running mesh's and never lower. So a mesh
//! started again may say `stale` where one that looked again since still says `ok`; it never gives an answer beyond the lifetime without
//! a mark. What is not held at all is `E_FOREIGN_UNAVAILABLE`.
//!
//! In the cases that count from the recording (11 to 13) the store of A records at the system clock, which is the mesh's own, as the
//! mesh's program sets it (`src/bin/datumesh-mesh.rs`): without a recording clock `recorded` would be the `tx` of March, long past every
//! lifetime. In the others it has none, as in `foreign_new_way.rs`. Why not in all: with a recording clock a version fetched during a
//! question is recorded after that question's arrival, and is not seen by it but by the next. So the first question over a cell of B is
//! asked until it has a value ([`held`]): what that first question itself gives is held in `foreign_first_question.rs`.
//!
//! Cases 7 and 10: the change is seen. 11: B is stopped and the lifetime over. 12: the running mesh and the one started again, side by
//! side: not looked at again since the import (12), looked at again (12b), held and never served (12c). 13: within the lifetime. 14:
//! what rests on no other mesh needs none. 15: B is back.
mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use datumesh_core::json::Value;
use datumesh_store::{PgStore, PoolOptions};

const A: &str = "mesh-a.example";
const B: &str = "mesh-b.example";
const NUM: &str =
    r#"{"args":{"k":{"type":"string","valid":false}},"order":["k"],"returns":{"type":"number","unit":"1"}}"#;
/// `part(k)`, whose one id is listed.
const PART: &str = r#"{"args":{"k":{"extent":["x"],"type":"string","valid":false}},"order":["k"],"returns":{"type":"number","unit":"1"}}"#;
const TX1: &str = "2026-03-02T09:00:00.000000Z";
const TX2: &str = "2026-03-03T09:00:00.000000Z";
const TX3: &str = "2026-03-04T09:00:00.000000Z";

/// The figures over B's cell c: by a way that moved to it, cited plainly, one level above, and through a list.
const FIGURES: [&str; 4] = ["top", "plain", "above", "total"];

fn k() -> datumesh_core::Args {
    args(&[("k", s("x"))])
}

/// A and B: A reads B through `peers`; the lifetime of current cells is `ttl` seconds (`ttl.current`, `ttl.binding`).
/// `recording`: A's store records at the system clock.
async fn world(ttl: u64, recording: bool) -> (Node, Node) {
    let b = Node::start(B, |_| {}).await;
    for f in ["c", "d"] {
        b.stored(&format!("{B}/{f}"), NUM);
    }
    let b_base = b.base.clone();
    let db = Arc::new(TestDb::migrated());
    let mut options = PoolOptions::new().max_size(40);
    if recording {
        options = options.recording_clock(Arc::new(now));
    }
    let store = Arc::new(bl(|| PgStore::connect_with(&db.url(), options).unwrap()));
    let a = Node::start_on_store(
        Setup { db: Some(db), ..Setup::new(A) },
        store,
        |c| {
            c.peers.insert(B.into(), b_base.clone());
            c.ttl.current = Duration::from_secs(ttl);
            c.ttl.binding = Duration::from_secs(ttl);
        },
        |x| x,
    )
    .await;
    for f in ["a", "b"] {
        a.stored(&format!("{A}/{f}"), NUM);
    }
    for f in ["c", "d"] {
        let m = a.mesh.clone();
        let name = format!("{B}/{f}");
        tokio::task::spawn_blocking(move || m.foreign().ensure_name(&name).unwrap()).await.unwrap();
    }
    a.formula(&format!("{A}/top"), &format!("if {A}/a(k: k) = 1 then {A}/b(k: k) else {B}/c(k: k)"), NUM);
    a.formula(&format!("{A}/plain"), &format!("{B}/c(k: k) * 1"), NUM);
    a.formula(&format!("{A}/above"), &format!("{A}/plain(k: k) + 0"), NUM);
    a.formula(&format!("{A}/part"), &format!("{B}/c(k: k) * 1"), PART);
    a.formula(&format!("{A}/total"), &format!("sum({A}/part(k: *)) + {A}/b(k: k) * 0"), NUM);
    // Rests on A's cells alone.
    a.formula(&format!("{A}/own"), &format!("{A}/b(k: k) * 2"), NUM);
    // Over a cell of B that nobody asks for while B can be reached.
    a.formula(&format!("{A}/unread"), &format!("{B}/d(k: k) * 1"), NUM);
    (a, b)
}

/// The world with c = 10, `a` = `way` (1: `top` reads b; 2: it reads c) and b = 10.
async fn filled(ttl: u64, way: &str, recording: bool) -> (Node, Node) {
    let (a, b) = world(ttl, recording).await;
    put_a(&a, "a", way, TX1);
    put_a(&a, "b", "10", TX1);
    put_b(&b, "c", "10", TX1);
    put_b(&b, "d", "5", TX1);
    (a, b)
}

/// The same, with every figure asked until it is 10, and so held. Without a recording clock that is the first question; with one the
/// question that fetches c may not see it (`foreign_first_question.rs`).
async fn held(ttl: u64, way: &str, recording: bool) -> (Node, Node) {
    let (a, b) = filled(ttl, way, recording).await;
    for f in FIGURES {
        let mut asked = 1;
        loop {
            let (v, r) = value(&a, f, "").await;
            if v == "10" {
                break;
            }
            assert!(recording && asked < 4, "{f}: question {asked}: {}", r.text());
            asked += 1;
        }
    }
    assert_eq!(value(&a, "own", "").await.0, "20");
    (a, b)
}

/// A new mesh A over the store of `a`, which may still run: it knows nothing but the store.
async fn started_again(a: &Node, b: &Node, ttl: u64) -> Node {
    let b_base = b.base.clone();
    Node::start_on_store(
        Setup { host: A.into(), key: a.key.clone(), listen: "127.0.0.1:0".into(), db: Some(a.db.clone()) },
        a.store.clone(),
        |c| {
            c.peers.insert(B.into(), b_base.clone());
            c.ttl.current = Duration::from_secs(ttl);
            c.ttl.binding = Duration::from_secs(ttl);
        },
        |x| x,
    )
    .await
}

fn put_a(a: &Node, f: &str, v: &str, tx: &str) {
    a.put_value(&format!("{A}/{f}"), &k(), n(v), tx);
}

fn put_b(b: &Node, f: &str, v: &str, tx: &str) {
    b.put_value(&format!("{B}/{f}"), &k(), n(v), tx);
}

fn value_of(r: &Resp) -> String {
    r.json().get("receipt").and_then(|x| x.get("value")).and_then(Value::as_str).unwrap_or("").to_string()
}

async fn value(a: &Node, f: &str, extra: &str) -> (String, Resp) {
    let r = a.get(&format!("/cell/{A}/{f}?k=x{extra}")).await;
    (value_of(&r), r)
}

/// The answer in one line: status, outcome, the value or the error with its detail, and whether its age stands beside it.
fn said(r: &Resp) -> String {
    let v = r.json();
    let text = |m: &str| v.get(m).and_then(Value::as_str).unwrap_or("-").to_string();
    let aged = if v.get("age_seconds").is_some() { " with its age" } else { "" };
    format!("{} {} [{}] {} {}{aged}", r.status, r.outcome(), value_of(r), text("error"), text("detail"))
}

const OK: &str = "200 ok [10] - -";
const STALE: &str = "200 stale [10] - - with its age";
const UNAVAILABLE: &str = "502 error [] E_FOREIGN_UNAVAILABLE refused";

async fn after_the_lifetime() {
    tokio::time::sleep(Duration::from_millis(1300)).await;
}

/// 7. A RESTARTED mesh A (a new Mesh over the same store) asks each figure over c after c changed: the new value.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_7_a_restarted_mesh_sees_the_change() {
    let (mut a, b) = held(1, "2", false).await;
    put_b(&b, "c", "99", TX3);
    a.stop().await;
    let a2 = started_again(&a, &b, 1).await;
    after_the_lifetime().await;
    for f in FIGURES {
        let (v, r) = value(&a2, f, "").await;
        assert_eq!(v, "99", "{f}: {}", said(&r));
    }
}

/// 7b. The same, each figure the first question of a mesh of its own: none is mended by the question before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_7b_each_figure_as_the_first_question_after_the_start() {
    for f in FIGURES {
        let (mut a, b) = held(1, "2", false).await;
        put_b(&b, "c", "99", TX3);
        a.stop().await;
        let a2 = started_again(&a, &b, 1).await;
        after_the_lifetime().await;
        let (v, r) = value(&a2, f, "").await;
        assert_eq!(v, "99", "{f}: {}", said(&r));
    }
}

/// 10. Two mesh A instances on one database: `top` asked at the first (the receipt kept, citing a and b), c changes on B, asked at
/// the second: the new value.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_10_two_instances_of_a_on_one_database() {
    let (a, b) = held(1, "1", false).await;
    put_a(&a, "a", "2", TX2);
    assert_eq!(value(&a, "top", "").await.0, "10", "c is on the way now, and equal: the old receipt is kept");
    put_b(&b, "c", "99", TX3);
    let a2 = started_again(&a, &b, 1).await;
    after_the_lifetime().await;
    let (v, r) = value(&a2, "top", "").await;
    assert_eq!(v, "99", "asked at the other instance: {}", said(&r));
}

/// 11. Restarted A with B stopped, the lifetime over: never an old answer without a mark. Each figure is `stale` with its age, B's own
/// cell too, and asked again it is the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_11_restarted_a_with_b_stopped_gives_no_old_answer_without_a_mark() {
    let (mut a, mut b) = held(1, "2", true).await;
    a.stop().await;
    b.stop().await;
    let a2 = started_again(&a, &b, 1).await;
    after_the_lifetime().await;
    let mut paths: Vec<String> = FIGURES.iter().map(|f| format!("/cell/{A}/{f}?k=x")).collect();
    paths.push(format!("/cell/{B}/c?k=x"));
    for path in paths {
        for again in ["", ", asked again"] {
            let r = a2.get(&path).await;
            assert_eq!(said(&r), STALE, "{path}{again}: {}", r.text());
            assert!(age_of(&r) >= 1, "{path}{again}: more than the lifetime has passed: {}", r.text());
        }
    }
    // Nothing of d is held: there is no last answer to give.
    assert_eq!(said(&value(&a2, "unread", "").await.1), UNAVAILABLE);
}

/// 12. The running mesh and the one started again, side by side over one store, B stopped and the lifetime over, and the running one has
/// not looked again since the import: the same answer, and the ages equal within 2 seconds, that of the one started again never lower.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_12_with_b_stopped_the_restarted_mesh_answers_as_the_running_one() {
    let (a, mut b) = held(1, "2", true).await;
    b.stop().await;
    let a2 = started_again(&a, &b, 1).await;
    after_the_lifetime().await;
    for f in FIGURES {
        let (running, again) = (value(&a, f, "").await.1, value(&a2, f, "").await.1);
        assert_eq!(said(&running), STALE, "{f}: the running mesh: {}", running.text());
        assert_eq!(said(&again), STALE, "{f}: started again: {}", again.text());
        assert_eq!(running.json().get("receipt"), again.json().get("receipt"), "{f}: the same receipt");
        let (now, then) = (age_of(&running), age_of(&again));
        assert!((now..=now + 2).contains(&then), "{f}: the running mesh {now} s, started again {then} s");
    }
    // One that nobody asked before, over a cell that is not held.
    for (who, m) in [("running", &a), ("started again", &a2)] {
        assert_eq!(said(&value(m, "unread", "").await.1), UNAVAILABLE, "{who}");
    }
}

/// 12b. The running mesh HAS looked again since the import, and found nothing new; that look is recorded nowhere. B stops, within the
/// lifetime of that look: the running one says `ok`, the one started again `stale`, with the age since the recording.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_12b_a_look_that_found_nothing_new_is_known_to_the_running_mesh_alone() {
    let (a, mut b) = held(4, "2", true).await;
    let a2 = started_again(&a, &b, 4).await;
    tokio::time::sleep(Duration::from_millis(4300)).await;
    assert_eq!(said(&value(&a, "plain", "").await.1), OK, "the lifetime is over: B is asked again");
    b.stop().await;
    let running: Vec<Resp> = [value(&a, "plain", "").await.1, value(&a, "above", "").await.1].into();
    for (f, running) in ["plain", "above"].into_iter().zip(running) {
        assert_eq!(said(&running), OK, "{f}: the running mesh: {}", running.text());
        let again = value(&a2, f, "").await.1;
        assert_eq!(said(&again), STALE, "{f}: started again: {}", again.text());
        assert!(age_of(&again) >= 4, "{f}: the age is since the recording: {}", again.text());
        assert_eq!(running.json().get("receipt"), again.json().get("receipt"), "{f}: the same receipt");
    }
}

/// 12c. B's own cell is held, since figures read it, and nobody asked for it itself: the running mesh has no answer it served, and says
/// `E_FOREIGN_UNAVAILABLE`; the one started again cannot tell, and gives what it holds as `stale` with its age. Accepted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_12c_a_cell_held_and_never_served_is_stale_after_a_start() {
    let (a, mut b) = held(1, "2", true).await;
    b.stop().await;
    let a2 = started_again(&a, &b, 1).await;
    after_the_lifetime().await;
    let path = format!("/cell/{B}/c?k=x");
    let (running, again) = (a.get(&path).await, a2.get(&path).await);
    assert_eq!(said(&running), UNAVAILABLE, "the running mesh: {}", running.text());
    assert_eq!(said(&again), STALE, "started again: {}", again.text());
    assert!(age_of(&again) >= 1, "{}", again.text());
}

/// `age_seconds` of an envelope: an integer.
fn age_of(r: &Resp) -> u64 {
    let v = r.json();
    let v = v.get("age_seconds").unwrap_or_else(|| panic!("no age: {}", r.text()));
    String::from_utf8(v.to_jcs()).unwrap().parse().unwrap()
}

/// 13. Within the lifetime (an hour), counted from the recording, B stopped: `ok` in both, now and as of an instant after the import.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_13_within_the_lifetime_both_meshes_give_the_figure_as_it_is() {
    let (a, mut b) = held(3600, "2", true).await;
    let imported = now();
    b.stop().await;
    let a2 = started_again(&a, &b, 3600).await;
    let mut wrong = Vec::new();
    for f in FIGURES {
        for extra in [String::new(), format!("&asof={imported}")] {
            for (who, m) in [("running", &a), ("started again", &a2)] {
                let r = value(m, f, &extra).await.1;
                if said(&r) != OK {
                    wrong.push(format!("{who}: {f}{extra}: {}", said(&r)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// 14. A figure over A's cells alone, held or new, is given after a start although B is down.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_14_a_figure_over_no_other_mesh_needs_none() {
    let (mut a, mut b) = held(1, "1", false).await;
    a.stop().await;
    b.stop().await;
    let a2 = started_again(&a, &b, 1).await;
    after_the_lifetime().await;
    let (_, r) = value(&a2, "own", "").await;
    assert_eq!(said(&r), "200 ok [20] - -", "{}", r.text());
    // `top` reads b while a is 1: c is not on its way.
    let (_, r) = value(&a2, "top", "").await;
    assert_eq!(said(&r), "200 ok [10] - -", "{}", r.text());
    put_a(&a2, "b", "11", TX2);
    assert_eq!(value(&a2, "own", "").await.0, "22");
}

/// 15. B was down at the start, and is back with another value: the new value, soon, whatever was answered in between.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_15_when_b_is_back_the_restarted_mesh_sees_the_change() {
    let (mut a, mut b) = held(1, "2", false).await;
    a.stop().await;
    b.stop().await;
    let a2 = started_again(&a, &b, 1).await;
    after_the_lifetime().await;
    for f in FIGURES {
        let r = value(&a2, f, "").await.1;
        assert_ne!(r.outcome(), "ok", "{f}: {}", said(&r));
    }
    let b2 = Node::start_with(
        Setup { host: B.into(), key: b.key.clone(), listen: b.addr.to_string(), db: Some(b.db.clone()) },
        |_| {},
        |x| x,
    )
    .await;
    put_b(&b2, "c", "99", TX3);
    let t0 = Instant::now();
    for f in FIGURES {
        loop {
            let (v, r) = value(&a2, f, "").await;
            if v == "99" {
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(20), "{f}: {}", said(&r));
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
}
