//! http 0.6.1, CONTRACT-patch-0.6.1 item 4 (4a, 4b): a `/cell` or `/cells` request whose request (cell id,
//! `asof`, pin: `datumesh_core::Request`) matches a job in the table is answered from it.
//! Written first; FAIL until then.
//!
//! Fixture: `<A>/slow(tag)` in the test runtime `count`, which sleeps its body's milliseconds and counts its
//! evaluations per `tag` (each test uses its own tags), read as of a named past instant ([`PAST`]): such a read
//! stores nothing (G10), so today every repeat of the `/cell` request starts a new evaluation and a new job
//! (REHEARSAL-guard-0.5.5.md §2).

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use datumesh_core::json::Value;
use datumesh_core::{Arg, Cell, FunctionDescriptor, Scalar};
use datumesh_engine::{Budget, EvalError, Inputs, Runtime};

const A: &str = "mesh-a.example";
/// A named past instant, after the binding (BIND_TX, 2020) and before now.
const PAST: &str = "2026-01-01T00:00:00.000000Z";

static EVALS: Mutex<BTreeMap<String, u32>> = Mutex::new(BTreeMap::new());

/// Evaluations started for `tag`.
fn evals(tag: &str) -> u32 {
    EVALS.lock().unwrap().get(tag).copied().unwrap_or(0)
}

/// `lang = "count"`: as the common `sleep` runtime, and counts each evaluation's start by `tag`.
struct Count;

impl Runtime for Count {
    fn lang(&self) -> &str {
        "count"
    }
    fn evaluate(
        &self,
        d: &FunctionDescriptor,
        cell: &Cell,
        _inputs: &mut dyn Inputs,
        budget: &mut Budget,
    ) -> Result<Scalar, EvalError> {
        budget.charge(1)?;
        let tag = match cell.args.get("tag") {
            Some(Arg::Value(v)) => v.clone(),
            _ => return Err(EvalError::Runtime("tag".into())),
        };
        *EVALS.lock().unwrap().entry(format!("{tag:?}")).or_default() += 1;
        let ms: u64 = d.body.trim().parse().map_err(|_| EvalError::Runtime("body".into()))?;
        std::thread::sleep(Duration::from_millis(ms));
        Ok(tag)
    }
}

/// A mesh with a budget of 1 s, `cfg` applied, and `<A>/slow` sleeping `ms`.
async fn world(ms: u64, cfg: impl FnOnce(&mut datumesh_http::Config)) -> Node {
    let a = Node::start_with(
        Setup::new(A),
        |c| {
            c.budget = Duration::from_secs(1);
            cfg(c);
        },
        |b| b.runtime(Arc::new(Count)),
    )
    .await;
    a.function(&format!("{A}/slow"), "count", &ms.to_string(), &[], TAG_SIG);
    a
}

/// The counter key of a tag, as [`Count`] records it.
fn key(tag: &str) -> String {
    format!("{:?}", s(tag))
}

fn cell(tag: &str) -> String {
    format!("/cell/{A}/slow?tag={tag}&asof={PAST}")
}

fn job_of(r: &Resp) -> (String, String) {
    assert_eq!(r.status, 202, "{}", r.text());
    let v = r.json();
    let job = v.get("job").and_then(Value::as_str).unwrap_or_else(|| panic!("no job: {}", r.text())).to_string();
    let poll = v.get("poll").and_then(Value::as_str).unwrap_or_else(|| panic!("no poll: {}", r.text())).to_string();
    assert!(v.get("estimate_seconds").is_some(), "{}", r.text());
    (job, poll)
}

/// Polls `/jobs/<job>` until it is no longer pending (at most 30 s).
async fn finish(a: &Node, job: &str) -> Resp {
    let t0 = Instant::now();
    loop {
        let p = a.get(&format!("/jobs/{job}")).await;
        if p.status != 202 {
            return p;
        }
        assert!(t0.elapsed() < Duration::from_secs(30), "the job never completes");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn reused(a: &Node, state: &str) -> f64 {
    metric(&a.get("/metrics").await.text(), &format!("datumesh_jobs_reused_total{{state=\"{state}\"}}"))
}

/// Item 4a, still running: a repeat of the request is answered 202 with the same job id and poll URL, at once,
/// and no second evaluation starts. `datumesh_jobs_reused_total{state="running"}` counts it (4b).
/// Today: a second job (another id) and a second evaluation.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p061_4a_running_job_answers_a_repeat_with_the_same_job() {
    let a = world(5000, |_| {}).await;
    let (job, poll) = job_of(&a.get(&cell("run")).await);
    assert!(poll.ends_with(&format!("/jobs/{job}")), "{poll}");
    assert_eq!(evals(&key("run")), 1);

    let t1 = Instant::now();
    let r2 = a.get(&cell("run")).await;
    let second = t1.elapsed();
    let (job2, poll2) = job_of(&r2);
    assert_eq!((&job2, &poll2), (&job, &poll), "the same job for the same request");
    assert!(second < Duration::from_millis(500), "answered from the table, not after the budget: {second:?}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(evals(&key("run")), 1, "no second evaluation starts");
    assert_eq!(reused(&a, "running").await, 1.0);
    assert_eq!(metric(&a.get("/metrics").await.text(), "datumesh_jobs_created_total"), 1.0);

    // Another request (another tag; the same tag at another asof) is not that job.
    let other = a.get(&format!("/cell/{A}/slow?tag=run&asof=2026-01-02T00:00:00.000000Z")).await;
    let (job3, _) = job_of(&other);
    assert_ne!(job3, job, "another asof is another request");

    let done = finish(&a, &job).await;
    assert_eq!(done.status, 200, "{}", done.text());
}

/// Item 4a, completed and not expired: a repeat of the request is answered with the job's envelope exactly as a
/// poll answers it (status and bytes), with no evaluation; `datumesh_jobs_reused_total{state="done"}` counts it.
/// Today: 202 and a new job, every time (REHEARSAL-guard-0.5.5.md §2).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p061_4a_done_job_answers_a_repeat_with_its_envelope() {
    let a = world(1500, |_| {}).await;
    let (job, _) = job_of(&a.get(&cell("done")).await);
    let polled = finish(&a, &job).await;
    assert_eq!(polled.status, 200, "{}", polled.text());
    assert_eq!(polled.outcome(), "ok");

    let t1 = Instant::now();
    let r = a.get(&cell("done")).await;
    let took = t1.elapsed();
    assert_eq!(r.status, polled.status, "{}", r.text());
    assert_eq!(r.text(), polled.text(), "the job's envelope, exactly as a poll answers it");
    assert!(took < Duration::from_millis(500), "{took:?}");
    assert_eq!(evals(&key("done")), 1, "no second evaluation");
    assert_eq!(reused(&a, "done").await, 1.0);
    // And again: still the job's (its TTL runs from the first serving, 300 s).
    let r = a.get(&cell("done")).await;
    assert_eq!(r.text(), polled.text());
    assert_eq!(evals(&key("done")), 1);
    assert_eq!(reused(&a, "done").await, 2.0);
}

/// Item 4a for `/cells`: a batch item whose request matches a job is answered from it: a running job as 202
/// `pending` with the same job, and no second evaluation; a done job with its envelope. And a `/cell` request
/// matching a job a batch created gets that job.
/// Today: each batch item starts its own evaluation and job.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p061_4a_batch_items_reuse_jobs_both_ways() {
    let a = world(4000, |_| {}).await;
    let item = |tag: &str| format!("{A}/slow?tag={tag}&asof={PAST}");
    let batch = |items: &[String]| serde_json::to_vec(&serde_json::json!(items)).unwrap();
    let items_of = |r: &Resp| -> Vec<serde_json::Value> {
        assert_eq!(r.status, 200, "{}", r.text());
        serde_json::from_slice::<serde_json::Value>(&r.body).unwrap().as_array().unwrap().clone()
    };

    // A job made by /cell, then the batch: the same job.
    let (job, poll) = job_of(&a.get(&cell("b1")).await);
    let r = a.post("/cells", batch(&[item("b1")])).await;
    let items = items_of(&r);
    assert_eq!(items[0]["status"], 202, "{}", r.text());
    assert_eq!(items[0]["envelope"]["job"].as_str(), Some(job.as_str()), "{}", r.text());
    assert_eq!(items[0]["envelope"]["poll"].as_str(), Some(poll.as_str()));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(evals(&key("b1")), 1, "no second evaluation for the batch");

    // A job made by the batch, then /cell: the same job.
    let r = a.post("/cells", batch(&[item("b2")])).await;
    let items = items_of(&r);
    assert_eq!(items[0]["status"], 202, "{}", r.text());
    let job_b = items[0]["envelope"]["job"].as_str().unwrap().to_string();
    let (job2, _) = job_of(&a.get(&cell("b2")).await);
    assert_eq!(job2, job_b, "/cell gets the batch's job");
    tokio::time::sleep(Duration::from_millis(300)).await;
    // The engine evaluates one computed cell at a time (its evaluator lock): b2 may still wait behind b1 here,
    // so "no second evaluation" is at most one now, and exactly one once its job is done (below).
    assert!(evals(&key("b2")) <= 1, "no second evaluation for /cell");

    // Done: the batch item is the job's envelope.
    let polled = finish(&a, &job).await;
    assert_eq!(polled.status, 200, "{}", polled.text());
    let r = a.post("/cells", batch(&[item("b1")])).await;
    let items = items_of(&r);
    assert_eq!(items[0]["status"], 200, "{}", r.text());
    let want: serde_json::Value = serde_json::from_slice(&polled.body).unwrap();
    assert_eq!(items[0]["envelope"], want, "the job's envelope");
    assert_eq!(evals(&key("b1")), 1);
    assert_eq!(finish(&a, &job_b).await.status, 200);
    assert_eq!(evals(&key("b2")), 1, "the batch's job was evaluated once");
}

/// Item 4b, count: a repeat of a running job's request needs no new table entry, so with the table full
/// (`DATUMESH_MAX_JOBS` = 1) it is still answered with that job; another request is `E_EVAL_UNAVAILABLE`, as
/// today. Today: the repeat is `E_EVAL_UNAVAILABLE` too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p061_4b_full_table_still_answers_a_repeat_of_its_job() {
    let a = world(4000, |c| c.max_jobs = 1).await;
    let (job, _) = job_of(&a.get(&cell("full")).await);
    let other = a.get(&cell("full-other")).await;
    assert_eq!(other.json().get("error").and_then(Value::as_str), Some("E_EVAL_UNAVAILABLE"), "{}", other.text());
    let (again, _) = job_of(&a.get(&cell("full")).await);
    assert_eq!(again, job);
    assert_eq!(evals(&key("full")), 1);
}

/// Item 4b, age: a completed answer lives `DATUMESH_JOB_TTL` (300 s, the least allowed) after it is first
/// served; then it is forgotten, from the request index too, and a repeat of the request evaluates again (a new
/// job). Takes about five minutes.
/// Today: fails at the first repeat (a new job at once, not the job's envelope).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p061_4b_after_the_ttl_a_repeat_evaluates_again() {
    let a = world(1200, |c| c.ttl.job = Duration::from_secs(300)).await;
    let (job, _) = job_of(&a.get(&cell("ttl")).await);
    let polled = finish(&a, &job).await;
    let served = Instant::now();
    assert_eq!(polled.status, 200, "{}", polled.text());
    let r = a.get(&cell("ttl")).await;
    assert_eq!(r.text(), polled.text(), "within the TTL: the job's envelope");
    assert_eq!(evals(&key("ttl")), 1);

    tokio::time::sleep(Duration::from_secs(302).saturating_sub(served.elapsed())).await;
    let p = a.get(&format!("/jobs/{job}")).await;
    assert_eq!(p.json().get("error").and_then(Value::as_str), Some("E_JOB_UNKNOWN"), "{}", p.text());
    let r = a.get(&cell("ttl")).await;
    let (job2, _) = job_of(&r);
    assert_ne!(job2, job, "expired: evaluated again, a new job");
    assert_eq!(evals(&key("ttl")), 2);
    let done = finish(&a, &job2).await;
    assert_eq!(done.status, 200);
}

/// Decided 28 Nov (CONTRACT-patch-0.6.1, the test writer's readings), item 4a: a completed job is reused only for
/// a request with a named `asof`. A current read (no `asof`) repeated after its job completed is answered as
/// today: by the mesh's read path (the receipt stored when the job completed, which the memo and store answer at
/// once, with no new runtime call), never from the job's envelope. So its answer is a current read's (`Link:
/// rel="canonical"` to its as-of form, not `no-store`), and `datumesh_jobs_reused_total{state="done"}` stays 0.
/// Passes today (nothing is reused today); pinned so 4a does not serve a current read from the job table.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p061_4a_a_done_job_of_a_current_read_is_not_reused() {
    let a = world(1500, |_| {}).await;
    let current = format!("/cell/{A}/slow?tag=cur");
    let (job, _) = job_of(&a.get(&current).await);
    let polled = finish(&a, &job).await;
    assert_eq!(polled.status, 200, "{}", polled.text());
    assert_eq!(evals(&key("cur")), 1);

    let r = a.get(&current).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.json().get("receipt"), polled.json().get("receipt"), "the stored receipt, nothing newer was written");
    assert_ne!(r.header("cache-control").as_deref(), Some("no-store"), "a current read's answer, not the job's");
    let link = r.header("link").unwrap_or_default();
    assert!(link.contains("rel=\"canonical\"") && link.contains("asof="), "a current read's Link: {link:?}");
    assert_eq!(evals(&key("cur")), 1, "answered by the read path from the stored receipt, as today");
    let reused = reused(&a, "done").await;
    assert!(reused.is_nan() || reused == 0.0, "a current read is never served from a completed job: {reused}");
}
