//! `MeshBuilder::cache_megabytes(n)` also bounds the mesh's own caches of answers (track 1, 25 Dec; test writer's; the mesh
//! side is not written yet when these tests are: a share of that setting by an estimate in bytes, 0 keeps nothing there either).
//!
//! 1. the answers (status, and the receipt's value) of many different cells, asked twice and in turn, are the same with 0, 1
//!    and the default (a body asked again is the same bytes within one mesh);
//! 2. `stale` after another mesh fails: with the default as today (a receipt served before, `stale`); with 0 no last good
//!    answer is kept, so none is given: the request is the error `E_FOREIGN_UNAVAILABLE` (502) (the spec's `stale` is "a receipt
//!    for the cell before", which a mesh that keeps nothing has not; if the spec is read otherwise, this test changes);
//! 3. a child process (this binary again) with `cache_megabytes(8)` over some thousands of different cells whose memory bends:
//!    RssAnon after 4,000 different cells is not far above that after 1,000 (read from the child's line anywhere in its text).

mod common;

use std::time::Duration;

use common::*;
use datumesh_core::json::Value;

const A: &str = "mesh-a.example";
const B: &str = "mesh-b.example";
const SIG: &str = r#"{"args":{"i":{"type":"number","unit":"EUR","valid":false}},"order":["i"],"returns":{"type":"number","unit":"EUR"}}"#;

/// A mesh with `obs(i)` stored and `twice(i)` = obs * 2 (both for i below `cells`), cache_megabytes as given (None: the default).
async fn mesh(mb: Option<usize>, cells: usize) -> Node {
    let a = Node::start_with(
        Setup::new(A),
        |c| {
            c.rate.enabled = false;
            c.budget = Duration::from_secs(5);
        },
        move |b| match mb {
            Some(n) => b.cache_megabytes(n),
            None => b,
        },
    )
    .await;
    fast_commits(&a);
    a.stored(&format!("{A}/obs"), SIG);
    a.formula(&format!("{A}/twice"), &format!("{A}/obs(i: i) * 2"), SIG);
    let node = &a;
    tokio::task::block_in_place(|| load_obs(node, "obs", cells, 4, T1));
    a
}

/// The status and the receipt's value of each answer, in turn.
type Answers = Vec<(u16, Option<Vec<u8>>)>;

fn value_of(r: &Resp) -> Option<Vec<u8>> {
    r.json().get("receipt").and_then(|x| x.get("value")).map(Value::to_jcs)
}

fn paths(cells: usize) -> Vec<String> {
    (0..cells)
        .map(|i| if i % 2 == 0 { format!("/cell/{A}/obs?i={i}") } else { format!("/cell/{A}/twice?i={i}") })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_answers_of_many_cells_are_the_same_with_0_1_and_the_default() {
    const CELLS: usize = 300;
    let mut seen: Vec<(String, Answers)> = Vec::new();
    for (name, mb) in [("0", Some(0)), ("1", Some(1)), ("default", None)] {
        let a = mesh(mb, CELLS).await;
        let ps = paths(CELLS);
        let mut first = Vec::new();
        for p in &ps {
            let r = a.get(p).await;
            assert_eq!(r.status, 200, "{name}: {p}");
            first.push((r.status, value_of(&r), r.body.clone()));
        }
        // Asked again, in turn (the other way round): the same bytes within one mesh.
        for (p, f) in ps.iter().zip(&first).rev() {
            let r = a.get(p).await;
            assert_eq!((r.status, value_of(&r)), (f.0, f.1.clone()), "{name}: {p} again");
            assert_eq!(r.body, f.2, "{name}: {p}: the same body asked again");
        }
        seen.push((name.to_string(), first.into_iter().map(|(s, v, _)| (s, v)).collect()));
    }
    for (name, answers) in &seen[1..] {
        assert_eq!(answers, &seen[0].1, "cache_megabytes {name}: the same answers as with 0");
    }
}

/// With the default a cell of another mesh read before is `stale` once that mesh is down; with `cache_megabytes(0)` the mesh keeps
/// no last good answer and says `E_FOREIGN_UNAVAILABLE`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stale_after_another_mesh_fails_with_the_default_and_not_with_0() {
    for (name, mb) in [("default", None), ("0", Some(0usize))] {
        let mut b = Node::start(B, |c| {
            c.ttl.current = Duration::from_millis(500);
        })
        .await;
        let b_rate = format!("{B}/rate");
        b.stored(&b_rate, RATE_SIG);
        b.put_value(&b_rate, &args(&[("ccy", s("USD")), ("date", d("2026-03-01"))]), n("1.5"), T1);
        let b_addr = b.base.clone();
        let a = Node::start_with(
            Setup::new(A),
            |c| {
                c.budget = Duration::from_secs(1);
                c.ttl.current = Duration::from_millis(500);
                c.ttl.binding = Duration::from_millis(500);
                c.peers.insert(B.into(), b_addr.clone());
            },
            move |bld| match mb {
                Some(m) => bld.cache_megabytes(m),
                None => bld,
            },
        )
        .await;
        let path = format!("/cell/{B}/rate?ccy=USD&date=2026-03-01");
        let r = a.get(&path).await;
        assert_eq!((r.status, r.outcome().as_str()), (200, "ok"), "{name}: read through A while B is up");
        b.stop().await;
        tokio::time::sleep(Duration::from_millis(700)).await;
        let r = a.get(&path).await;
        match mb {
            None => assert_eq!((r.status, r.outcome().as_str()), (200, "stale"), "{name}: a receipt served before"),
            Some(_) => {
                assert_eq!(r.status, 502, "{name}: no last good answer is kept: {}", r.text());
                assert_eq!(r.json().get("error").and_then(Value::as_str), Some("E_FOREIGN_UNAVAILABLE"), "{name}");
            }
        }
    }
}

fn rss_anon_kb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|l| l.starts_with("RssAnon:")).expect("RssAnon in /proc/self/status");
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

async fn child() {
    const CELLS: usize = 4_000;
    let a = mesh(Some(8), CELLS).await;
    let mut at = Vec::new();
    for i in 0..CELLS {
        let r = a.get(&format!("/cell/{A}/twice?i={i}")).await;
        assert_eq!(r.status, 200, "{i}");
        if i + 1 == 1_000 || i + 1 == CELLS {
            at.push(rss_anon_kb());
        }
    }
    println!("KM_RSSANON_KB={},{}", at[0], at[1]);
}

/// With `cache_megabytes(8)` over thousands of different cells the process's memory bends: RssAnon after 4,000 different cells
/// is not far above that after 1,000. The margin (96 MB) is a good deal over 8 MB of kept answers and the allocator's noise, and
/// well under what unbounded caches of 3,000 more answers (each with its receipt, a few kB) and lists would add.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn memory_bends_with_8_megabytes_over_thousands_of_cells() {
    if std::env::var_os("KM_CHILD").is_some() {
        child().await;
        return;
    }
    let out = tokio::task::spawn_blocking(|| {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "memory_bends_with_8_megabytes_over_thousands_of_cells",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("KM_CHILD", "1")
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "the child\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    // The harness prints "test <name> ... " with no line end: the child's text can follow it on the same line.
    let line = stdout.lines().find_map(|l| l.split_once("KM_RSSANON_KB=").map(|p| p.1));
    let line = line.expect("the child's measurement");
    let (a, b) = line.split_once(',').unwrap();
    let (a, b): (u64, u64) = (a.trim().parse().unwrap(), b.trim().parse().unwrap());
    assert!(b < a + 96 * 1024, "RssAnon {a} kB after 1,000 cells, {b} kB after 4,000");
}
