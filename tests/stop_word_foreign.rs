//! The word `stop(text)` across two meshes and in a job (SPEC 5.5 `stop`, 9.6 "A stop that another mesh answers is a stop here",
//! 15.12; provisional; BRIEF-stop.md). Written from the specification before the source, NOT compiled or run here. PostgreSQL,
//! two meshes as `foreign_new_way.rs` makes them.
//!
//! 1. a job whose evaluation ends in a stop is answered, when it is polled, with the stop, the text and the cell;
//! 2. a figure here that reads a cell of ANOTHER mesh that stopped has stopped too, with that mesh's text and that mesh's cell,
//!    as the other mesh gave them; the same figure is a value again when the other mesh's cell is mended and its lifetime has
//!    passed (a stop is asked again, never kept);
//! 3. `otherwise(sum(...))` over such cells still stops.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use datumesh_core::{Cell, FunctionDescriptor, Scalar};
use datumesh_engine::{Budget, EvalError, Inputs, Runtime};
use serde_json::Value;

const A: &str = "mesh-a.example";
const B: &str = "mesh-b.example";
const TEXT_SLOW: &str = "The slow check says no: ask the clerk";
const TEXT_B: &str = "The other mesh says no: ask d";
const TX1: &str = "2026-03-02T09:00:00.000000Z";
const TX2: &str = "2026-03-03T09:00:00.000000Z";
const NUM: &str =
    r#"{"args":{"k":{"type":"string","valid":false}},"order":["k"],"returns":{"type":"number","unit":"1"}}"#;
const MANY: &str = r#"{"args":{"k":{"extent":["x","y"],"type":"string","valid":false}},"order":["k"],"returns":{"type":"number","unit":"1"}}"#;
const SCALE: &str = r#"{"args":{"scale":{"type":"number","unit":"1","valid":false}},"order":["scale"],"returns":{"type":"number","unit":"1"}}"#;

fn js(r: &Resp) -> Value {
    serde_json::from_slice(&r.body).unwrap_or_else(|e| panic!("not JSON ({e}): {}", r.text()))
}

// ---- 1. a job ---------------------------------------------------------------------------------------------------------

/// `lang = "slowstop"`: sleeps its body's milliseconds, then stops with a text of its own.
struct SlowStop;

impl Runtime for SlowStop {
    fn lang(&self) -> &str {
        "slowstop"
    }
    fn evaluate(
        &self,
        d: &FunctionDescriptor,
        _cell: &Cell,
        _inputs: &mut dyn Inputs,
        budget: &mut Budget,
    ) -> Result<Scalar, EvalError> {
        budget.charge(1)?;
        let ms: u64 = d.body.trim().parse().map_err(|_| EvalError::Runtime("body".into()))?;
        std::thread::sleep(Duration::from_millis(ms));
        Err(EvalError::Stopped(TEXT_SLOW.into()))
    }
}

/// A job that ends in a stop: the poll gives the stop, the text and the cell, 404, as the cell would have.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_whose_evaluation_stops_is_answered_with_the_stop() {
    let a =
        Node::start_with(Setup::new(A), |c| c.budget = Duration::from_secs(1), |b| b.runtime(Arc::new(SlowStop))).await;
    a.function(&format!("{A}/slow"), "slowstop", "1500", &[], TAG_SIG);
    let first = a.get(&format!("/cell/{A}/slow?tag=x")).await;
    assert_eq!(first.status, 202, "{}", first.text());
    let job = js(&first)["job"].as_str().unwrap_or_else(|| panic!("no job: {}", first.text())).to_string();
    let t0 = Instant::now();
    let done = loop {
        let p = a.get(&format!("/jobs/{job}")).await;
        if p.status != 202 {
            break p;
        }
        assert!(t0.elapsed() < Duration::from_secs(30), "the job never completes");
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    assert_eq!(done.status, 404, "{}", done.text());
    let v = js(&done);
    assert_eq!((v["outcome"].as_str(), v["fault"].as_str()), (Some("not_covered"), Some("E_FORMULA_STOP")), "{v}");
    assert_eq!(v["stop"], serde_json::json!({"text": TEXT_SLOW, "cell": format!(r#"{A}/slow(tag: "x")"#)}), "{v}");
    assert!(v.get("receipt").is_none(), "{v}");
}

// ---- 2 and 3. a stop that another mesh answers -----------------------------------------------------------------------

/// B: `d(k)` recorded (x: 0, y: 1) and `gate(k)` = `if d = 0 then 1 else stop(...)`. A reads B through `peers` and has `top(k)`
/// = B's gate + 1, `many(k)` over the ids x and y = B's gate + 0, and `total(scale)` = `otherwise(sum(many(k: *)), 7) * scale`.
async fn world() -> (Node, Node) {
    let b = Node::start(B, |_| {}).await;
    b.stored(&format!("{B}/d"), NUM);
    b.formula(&format!("{B}/gate"), &format!("if {B}/d(k: k) = 0 then 1 else stop(\"{TEXT_B}\")"), NUM);
    for (k, v) in [("x", "0"), ("y", "1")] {
        b.put_value(&format!("{B}/d"), &args(&[("k", s(k))]), n(v), TX1);
    }
    let b_base = b.base.clone();
    let a = Node::start(A, |c| {
        c.peers.insert(B.into(), b_base.clone());
        c.ttl.current = Duration::from_secs(1);
        c.ttl.binding = Duration::from_secs(1);
    })
    .await;
    let m = a.mesh.clone();
    let name = format!("{B}/gate");
    tokio::task::spawn_blocking(move || m.foreign().ensure_name(&name).unwrap()).await.unwrap();
    a.formula(&format!("{A}/top"), &format!("{B}/gate(k: k) + 1"), NUM);
    a.formula(&format!("{A}/many"), &format!("{B}/gate(k: k) + 0"), MANY);
    a.formula(&format!("{A}/total"), &format!("otherwise(sum({A}/many(k: *)), 7) * scale"), SCALE);
    (a, b)
}

/// 2. A figure here over a cell of B that stopped has B's text and B's cell.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_figure_over_another_meshs_cell_that_stopped_has_stopped_with_that_meshs_text_and_cell() {
    let (a, b) = world().await;
    let r = a.get(&format!("/cell/{A}/top?k=x")).await;
    assert_eq!(
        (r.status, js(&r)["receipt"]["value"].as_str().map(str::to_string)),
        (200, Some("2".into())),
        "{}",
        r.text()
    );
    let r = a.get(&format!("/cell/{A}/top?k=y")).await;
    assert_eq!(r.status, 404, "{}", r.text());
    let v = js(&r);
    assert_eq!((v["outcome"].as_str(), v["fault"].as_str()), (Some("not_covered"), Some("E_FORMULA_STOP")), "{v}");
    assert_eq!(v["stop"], serde_json::json!({"text": TEXT_B, "cell": format!(r#"{B}/gate(k: "y")"#)}), "B's cell: {v}");
    // It is B's statement and is asked again: B mends the cell, and after the lifetime of a current answer A has a value.
    b.put_value(&format!("{B}/d"), &args(&[("k", s("y"))]), n("0"), TX2);
    let t0 = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let r = a.get(&format!("/cell/{A}/top?k=y")).await;
        if r.status == 200 {
            assert_eq!(js(&r)["receipt"]["value"], "2", "{}", r.text());
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(6), "the stop was kept: {}", r.text());
    }
}

/// 3. An `otherwise` around the sum over cells one of which stopped on the other mesh still stops, with that mesh's cell.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_otherwise_around_a_sum_over_cells_that_stopped_elsewhere_still_stops() {
    let (a, _b) = world().await;
    let r = a.get(&format!("/cell/{A}/total?scale=1")).await;
    assert_eq!(r.status, 404, "{}", r.text());
    let v = js(&r);
    assert_eq!((v["outcome"].as_str(), v["fault"].as_str()), (Some("not_covered"), Some("E_FORMULA_STOP")), "{v}");
    assert_eq!(v["stop"], serde_json::json!({"text": TEXT_B, "cell": format!(r#"{B}/gate(k: "y")"#)}), "{v}");
}
