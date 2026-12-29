//! Several slow figures in one `POST /cells` (SPEC 5.5 "Jobs"; the module comment of src/jobs.rs). A figure that is not there
//! when the budget has passed becomes a job, and a job ends with the figure. NOT compiled or run where it was written. PostgreSQL.
//!
//! The fault: the batch works its figures out one after another. When it came to the second, it found that figure's own running
//! job, answered `pending` from it, and kept that `pending` as the job's result: the poll said "pending" until the job was
//! forgotten, while nobody was working on it. So every test here has a figure that is reached after the jobs were made.
//!
//! A figure takes [`SLOW`] milliseconds and the budget is one second, so the first figure of a batch is still being worked out when
//! the jobs are made. A batch of fewer than 64 is one chunk: one thread works it out, in the order asked. No test asks that
//! something be quick, only that it ends within [`PATIENCE`].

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
use checks_world::js;
use common::*;
use datumesh_core::{Cell, FunctionDescriptor};
use datumesh_engine::{Budget, EvalError, Inputs, Runtime};
use serde_json::{json, Value};

const A: &str = "mesh-a.example";
/// A named instant that has passed, after the binding of the functions.
const PAST: &str = "2026-01-01T00:00:00.000000Z";
/// What one figure takes, in milliseconds.
const SLOW: &str = "2500";
/// How long a poll goes on before the test gives up.
const PATIENCE: Duration = Duration::from_secs(120);

/// A mesh with a budget of one second and `<A>/slow(tag)`, which is its tag after [`SLOW`] milliseconds.
async fn world() -> Node {
    let a = Node::start(A, |c| {
        c.budget = Duration::from_secs(1);
        c.rate.enabled = false;
    })
    .await;
    a.function(&format!("{A}/slow"), "sleep", SLOW, &[], TAG_SIG);
    a
}

/// A request for the figure of `tag`, as of `asof` when there is one.
fn item(tag: &str, asof: Option<&str>) -> String {
    let asof = asof.map(|t| format!("&asof={t}")).unwrap_or_default();
    format!("{A}/slow?tag={tag}{asof}")
}

/// The items `{envelope, status}` of the answer to a batch.
async fn batch(a: &Node, items: &[String]) -> Vec<Value> {
    let r = a.post("/cells", serde_json::to_vec(&json!(items)).unwrap()).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let Value::Array(got) = js(&r) else { panic!("not an array: {}", r.text()) };
    assert_eq!(got.len(), items.len(), "{}", r.text());
    got
}

/// The job of each item of a batch, all of which must be pending.
fn jobs_of(got: &[Value]) -> Vec<String> {
    got.iter()
        .map(|i| {
            assert_eq!(i["status"], 202, "a slow figure is pending: {i}");
            i["envelope"]["job"].as_str().unwrap_or_else(|| panic!("no job: {i}")).to_string()
        })
        .collect()
}

/// Polls `job` until it is done. When no job of the mesh is running any more and the poll still says 202, the `pending` was kept as
/// the job's result: said at once, not after [`PATIENCE`].
async fn finish(a: &Node, job: &str) -> Resp {
    let t0 = Instant::now();
    loop {
        let running = metric(&a.get("/metrics").await.text(), "datumesh_jobs_running");
        let p = a.get(&format!("/jobs/{job}")).await;
        if p.status != 202 {
            return p;
        }
        assert!(running != 0.0, "nothing is being worked out and the job still says pending: {}", p.text());
        assert!(t0.elapsed() < PATIENCE, "the job does not end within {PATIENCE:?}: {}", p.text());
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// `r` is the signed figure of `tag`, and answers the request (`asof`, and `job` when it is a poll).
fn assert_figure(a: &Node, r: &Resp, tag: &str, asof: Option<&str>, job: Option<&str>) {
    assert_eq!(r.status, 200, "{tag}: {}", r.text());
    let id = a.cell_id(&format!("{A}/slow"), &args(&[("tag", s(tag))]));
    assert_eq!(check(r, &a.keys(), &id, asof, job), Ok("ok".into()), "{tag}: {}", r.text());
    assert_eq!(js(r)["receipt"]["value"], tag, "{}", r.text());
}

/// The batch asked once more, when its jobs are done, has every figure.
async fn assert_all_there(a: &Node, items: &[String], tags: &[&str]) {
    for (i, tag) in batch(a, items).await.iter().zip(tags) {
        assert_eq!(i["status"], 200, "asked again, {tag}: {i}");
        assert_eq!(i["envelope"]["outcome"], "ok", "asked again, {tag}: {i}");
        assert_eq!(i["envelope"]["receipt"]["value"], *tag, "asked again: {i}");
    }
}

/// Three slow figures in one batch: each job ends with its figure, the one that `GET /cell` gives.
async fn three_figures(asof: Option<&str>) {
    let a = world().await;
    let tags = ["one", "two", "three"];
    let items = tags.map(|t| item(t, asof));
    let jobs = jobs_of(&batch(&a, &items).await);
    // All jobs first: the engine works out one figure at a time, so a single question waits while another job is running.
    let mut ended = Vec::new();
    for (tag, job) in tags.iter().zip(&jobs) {
        let done = finish(&a, job).await;
        assert_figure(&a, &done, tag, asof, Some(job));
        ended.push(done);
    }
    for ((tag, item), done) in tags.iter().zip(&items).zip(&ended) {
        let single = a.get(&format!("/cell/{item}")).await;
        assert_figure(&a, &single, tag, asof, None);
        assert_eq!(js(done)["receipt"], js(&single)["receipt"], "{tag}: the job and GET /cell");
    }
    assert_all_there(&a, &items, &tags).await;
}

/// 1. Of a past instant. Before the repair the jobs of `two` and `three` keep `pending`, and `GET /cell` and the batch asked again
/// are given it too, since a done job answers a request that names its instant.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_job_of_a_batch_of_a_past_instant_ends_with_its_figure() {
    three_figures(Some(PAST)).await;
}

/// 2. Of now. Before the repair the jobs of `two` and `three` keep `pending` in the same way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_job_of_a_batch_of_now_ends_with_its_figure() {
    three_figures(None).await;
}

/// 3. The same figure twice. Before the repair the second is answered from the running job of its request, which is its own, and
/// that job keeps `pending`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_figure_twice_in_a_batch_ends_twice() {
    let a = world().await;
    for (tag, asof) in [("past", Some(PAST)), ("now", None)] {
        let items = [item(tag, asof), item(tag, asof)];
        for job in jobs_of(&batch(&a, &items).await) {
            assert_figure(&a, &finish(&a, &job).await, tag, asof, Some(&job));
        }
        assert_all_there(&a, &items, &[tag, tag]).await;
    }
}

/// 4. Two batches of the same figures at once, the second in the other order, so that each comes to a figure that is a running job of
/// the other. Before the repair each batch's second and third figure is answered from a running job, and its job keeps `pending`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_batches_of_the_same_figures_both_end() {
    let a = world().await;
    let tags = ["one", "two", "three"];
    let back = ["three", "two", "one"];
    let (items, items_back) = (tags.map(|t| item(t, Some(PAST))), back.map(|t| item(t, Some(PAST))));
    let (first, second) = tokio::join!(batch(&a, &items), batch(&a, &items_back));
    for (tags, got) in [(tags, first), (back, second)] {
        for (tag, job) in tags.iter().zip(jobs_of(&got)) {
            assert_figure(&a, &finish(&a, &job).await, tag, Some(PAST), Some(&job));
        }
    }
    assert_all_there(&a, &items, &tags).await;
}

/// 5. A running job is shared: `GET /cell` for a figure of the batch is told that figure's job, and makes none. That much was so
/// before the repair; what fails there is the end: the shared job keeps `pending`, for both who wait for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_single_request_shares_the_running_job_of_a_batch() {
    let a = world().await;
    let tags = ["one", "two", "three"];
    let items = tags.map(|t| item(t, Some(PAST)));
    let jobs = jobs_of(&batch(&a, &items).await);
    // The last figure: it is not begun before the two others are done, five seconds after the batch was asked.
    let single = a.get(&format!("/cell/{}", items[2])).await;
    assert_eq!(single.status, 202, "{}", single.text());
    assert_eq!(js(&single)["job"], jobs[2].as_str(), "the batch's job: {}", single.text());
    let created = metric(&a.get("/metrics").await.text(), "datumesh_jobs_created_total");
    assert_eq!(created, 3.0, "the single request makes no job of its own");
    assert_figure(&a, &finish(&a, &jobs[2]).await, tags[2], Some(PAST), Some(&jobs[2]));
}

// ---- with the checks beside the figure ------------------------------------------------------------------------------------

const ACCOUNT: &str = r#"{"args":{"account":{"type":"string","valid":false}},"order":["account"],"returns":{"type":"number","unit":"1"}}"#;

/// `lang = "slowzero"`, as in checks_jobs.rs: sleeps its body's milliseconds, and is 0.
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

/// 2, with `dm_checks=1`: one account as of two past instants, each a request of its own that is worked out anew. Before the repair
/// the job of the second keeps `pending`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_job_of_a_batch_that_asks_for_the_checks_has_them() {
    let a = Node::start_with(
        Setup::new(A),
        |c| {
            c.budget = Duration::from_secs(1);
            c.rate.enabled = false;
        },
        |b| b.runtime(Arc::new(SlowZero)),
    )
    .await;
    w::books_on(&a);
    let ns = w::ns_of(A);
    a.function(&format!("{ns}/slow"), "slowzero", SLOW, &[], ACCOUNT);
    let source = format!("{ns}/ledger/balance(account: account) + {ns}/slow(account: account)");
    let sig = datumesh_core::json::parse(ACCOUNT.as_bytes()).unwrap();
    bl(|| {
        let name = format!("{ns}/late");
        let def =
            datumesh_formula::definition::define_function(&name, &source, &sig, &Default::default(), &*a.store, w::N3)
                .unwrap_or_else(|e| panic!("define {name}: {e:?}"));
        datumesh_formula::definition::publish(&*a.store, &def, w::N3).unwrap();
    });
    let items =
        ["01", "02"].map(|day| format!("{ns}/late?account=1200&asof=2026-04-{day}T00:00:00.000000Z&dm_checks=1"));
    let checks = w::said([1, 1, 1, 1], &[w::day_call(&ns, "ledger/bank_agrees", "1200", w::D3)]);
    for job in jobs_of(&batch(&a, &items).await) {
        let done = finish(&a, &job).await;
        assert_eq!(done.status, 200, "{}", done.text());
        assert_eq!(js(&done)["receipt"]["value"], "1557", "{}", done.text());
        assert_eq!(js(&done)["checks"], checks, "{}", done.text());
    }
    for i in batch(&a, &items).await {
        assert_eq!((&i["status"], &i["envelope"]["receipt"]["value"]), (&json!(200), &json!("1557")), "again: {i}");
        assert_eq!(i["envelope"]["checks"], checks, "again: {i}");
    }
}
