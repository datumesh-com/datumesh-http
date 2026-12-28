//! The checks beside a figure that takes longer than the mesh waits (SPEC 5.5 "Jobs", 16.10; provisional; BRIEF-checks.md). Written from
//! the specification before the source, NOT compiled or run here. PostgreSQL. The books are those of `common/checks_world.rs`, one row
//! to a day; `late(account)` = the balance and a cell that takes two and a half seconds and is 0.
//!
//! 1. the pending answer echoes `checks: true`, the poll gives the figure and its checks, as core reads both; without the question
//!    neither has the member;
//! 2. a request matches a job only when both or neither asked: running, and done as of a named instant;
//! 3. the job of a reader who may see the check tells another reader nothing of it, neither by its address nor by a request that
//!    matches it.

#[path = "common/calculus.rs"]
mod calculus;
#[path = "common/checks_world.rs"]
mod checks_world;
mod common;
#[path = "common/crworld.rs"]
mod crworld;

use std::sync::Arc;
use std::time::{Duration, Instant};

use checks_world as w;
use checks_world::{js, said, D3, N3};
use common::*;
use datumesh_core::{Cell, FunctionDescriptor};
use datumesh_engine::{Budget, EvalError, Inputs, Runtime};
use datumesh_http::Config;
use serde_json::Value;

const A: &str = "mesh-a.example";
const ACCOUNT: &str = r#"{"args":{"account":{"type":"string","valid":false}},"order":["account"],"returns":{"type":"number","unit":"1"}}"#;

/// `lang = "slowzero"`: sleeps its body's milliseconds, and is 0.
struct SlowZero;

impl Runtime for SlowZero {
    fn lang(&self) -> &str {
        "slowzero"
    }
    fn evaluate(
        &self,
        d: &FunctionDescriptor,
        _cell: &Cell,
        _inputs: &mut dyn Inputs,
        budget: &mut Budget,
    ) -> Result<datumesh_core::Scalar, EvalError> {
        budget.charge(1)?;
        let ms: u64 = d.body.trim().parse().map_err(|_| EvalError::Runtime("body".into()))?;
        std::thread::sleep(Duration::from_millis(ms));
        Ok(n("0"))
    }
}

async fn world(cfg: impl FnOnce(&mut Config)) -> Node {
    let a = Node::start_with(
        Setup::new(A),
        |c| {
            c.budget = Duration::from_secs(1);
            c.rate.enabled = false;
            cfg(c);
        },
        |b| b.runtime(Arc::new(SlowZero)),
    )
    .await;
    w::books_on(&a);
    let ns = w::ns_of(A);
    a.function(&format!("{ns}/slow"), "slowzero", "2500", &[], ACCOUNT);
    let source = format!("{ns}/ledger/balance(account: account) + {ns}/slow(account: account)");
    let sig = datumesh_core::json::parse(ACCOUNT.as_bytes()).unwrap();
    bl(|| {
        let name = format!("{ns}/late");
        let def =
            datumesh_formula::definition::define_function(&name, &source, &sig, &Default::default(), &*a.store, N3)
                .unwrap_or_else(|e| panic!("define {name}: {e:?}"));
        datumesh_formula::definition::publish(&*a.store, &def, N3).unwrap();
    });
    a
}

fn late(more: &str) -> String {
    format!("/cell/{}/late?account=1200{more}", w::ns_of(A))
}

fn job_of(r: &Resp) -> String {
    assert_eq!(r.status, 202, "{}", r.text());
    js(r)["job"].as_str().unwrap_or_else(|| panic!("no job: {}", r.text())).to_string()
}

async fn finish(a: &Node, job: &str, headers: &[(&str, &str)]) -> Resp {
    let t0 = Instant::now();
    loop {
        let p = a.get_with(&format!("/jobs/{job}"), headers).await;
        if p.status != 202 {
            return p;
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "the job never completes");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn of_1200() -> Value {
    said([1, 1, 1, 1], &[w::day_call(&w::ns_of(A), "ledger/bank_agrees", "1200", D3)])
}

/// 1. The echo, and the answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_gives_what_the_request_asked_for() {
    let a = world(|_| {}).await;
    let id = a.cell_id(&format!("{}/late", w::ns_of(A)), &args(&[("account", s("1200"))]));
    let pending = a.get(&late("&dm_checks=1")).await;
    let job = job_of(&pending);
    assert_eq!(js(&pending)["request"], serde_json::json!({"cell_id": id, "checks": true}), "{}", pending.text());
    let req = || datumesh_core::Request::with_job(&id, None, &job).unwrap().with_checks();
    datumesh_core::check_answer(pending.status, &pending.body, &a.keys(), &req())
        .unwrap_or_else(|e| panic!("the pending answer: {e}: {}", pending.text()));
    // A poll while it runs echoes the same.
    let poll = a.get(&format!("/jobs/{job}")).await;
    if poll.status == 202 {
        assert_eq!(js(&poll)["request"]["checks"], true, "{}", poll.text());
    }
    let done = finish(&a, &job, &[]).await;
    assert_eq!((done.status, js(&done)["receipt"]["value"].as_str()), (200, Some("1557")), "{}", done.text());
    assert_eq!(js(&done)["checks"], of_1200(), "{}", done.text());
    datumesh_core::check_answer(done.status, &done.body, &a.keys(), &req())
        .unwrap_or_else(|e| panic!("the job's answer: {e}: {}", done.text()));
}

/// 2. Two requests of one cell, the one with the question and the other without, are two requests.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_matches_a_job_only_when_both_or_neither_asked() {
    let a = world(|_| {}).await;
    // As of a named instant that has passed: nothing is kept but the job, which answers what matches it.
    for (first, second, day) in [("", "&dm_checks=1", "01"), ("&dm_checks=1", "", "02")] {
        let past = format!("&asof=2026-04-{day}T00:00:00.000000Z");
        let (one, two) = (late(&format!("{past}{first}")), late(&format!("{past}{second}")));
        let asks = |more: &str| !more.is_empty();
        let job = job_of(&a.get(&one).await);
        let other = a.get(&two).await;
        assert_ne!(job_of(&other), job, "running: the other question is another request");
        assert_eq!(js(&other)["request"].get("checks").is_some(), asks(second), "{}", other.text());
        assert_eq!(job_of(&a.get(&one).await), job, "running: the same question is the same");
        for (path, job, asked) in [(&one, &job, asks(first)), (&two, &job_of(&other), asks(second))] {
            let want = asked.then(of_1200);
            let done = finish(&a, job, &[]).await;
            assert_eq!(js(&done).get("checks"), want.as_ref(), "{path}: {}", done.text());
            // Done: the request again, answered from its job or worked out anew.
            let mut again = a.get(path).await;
            if again.status == 202 {
                again = finish(&a, &job_of(&again), &[]).await;
            }
            assert_eq!(js(&again).get("checks"), want.as_ref(), "{path}, after it is done: {}", again.text());
            assert_eq!(js(&again)["receipt"]["value"], "1557", "{}", again.text());
        }
    }
}

/// 3. Alice may see the check, and the job is hers; its address and its request are anybody's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_job_of_one_reader_tells_another_nothing_of_a_check_he_may_not_see() {
    let a = world(|c| {
        let rule = format!(r#"{{"{}/ledger/bank_agrees":{{"principals":["alice"]}}}}"#, w::ns_of(A));
        c.policy = datumesh_http::config::Policy::from_json(rule.as_bytes()).unwrap();
        c.api_keys.insert_hash(
            &datumesh_core::sha256_hex(ALICE.as_bytes()),
            datumesh_http::apikeys::Principal { id: "alice".into(), per_minute: None },
        );
    })
    .await;
    let bearer = format!("Bearer {ALICE}");
    let alice = [("authorization", bearer.as_str())];
    let path = late("&asof=2026-04-01T00:00:00.000000Z&dm_checks=1");
    let job = job_of(&a.get_with(&path, &alice).await);
    let hers = finish(&a, &job, &alice).await;
    assert_eq!(js(&hers)["checks"], of_1200(), "alice: {}", hers.text());
    let told_nothing = |r: &Resp, way: &str| {
        assert!(!r.text().contains("bank_agrees"), "{way}: {}", r.text());
        if let Some(c) = js(r).get("checks") {
            assert_eq!(*c, said([0, 0, 0, 4], &[]), "{way}: {}", r.text());
        }
        assert!(!r.header("cache-control").unwrap_or_default().contains("public"), "{way}");
    };
    told_nothing(&a.get(&format!("/jobs/{job}")).await, "the address of her job");
    let mut his = a.get(&path).await;
    if his.status == 202 {
        his = finish(&a, &job_of(&his), &[]).await;
    }
    told_nothing(&his, "the same request");
    assert_eq!(js(&his)["checks"], said([0, 0, 0, 4], &[]), "his own answer: {}", his.text());
    // And hers is not made less by his.
    let mut again = a.get_with(&path, &alice).await;
    if again.status == 202 {
        again = finish(&a, &job_of(&again), &alice).await;
    }
    assert_eq!(js(&again)["checks"], of_1200(), "alice again: {}", again.text());
}
