//! A declaration CLOSED with `valid_to` (SPEC 9.2: never removed; 8.5; 10.3) as a RUNNING mesh answers it on GET /cell and POST /cells
//! (a standing-go test; provisional; written, not compiled or run). The close is recorded as a publisher does it, on a SECOND store
//! connection (`keydoc::with_declaration` and `put_namespace`, as `datumesh-mesh declare --valid-to` does through `declare_at`, which
//! refuses a `valid_from` before now, so the entry's start is kept as the seed's), so the mesh's process is not told. The mesh's clock is
//! the system's: the close T is a few seconds ahead, the test waits past it. Every wrong answer is collected and listed at the end; what
//! each case gives is printed (`--nocapture`).
//!
//! 1. A figure made before the close answers after it: the same receipt, `ok`, not `stale`.
//! 2. A NEW cell of the same function after T is `unlicensed` (403), no restart, also right after a sibling cell was answered just before
//!    T; the same in a batch on /cells, with an old and a new cell.
//! 3. After T the input changes: the figure is `unlicensed`, never the old receipt as `ok` nor as `stale`.
//! 4. Opened again from T2 (the first entry stays): a new cell is `ok`, its receipt `issued` at or after T2; the old figure answers.

mod common;

use std::time::Duration;

use common::*;
use datumesh_core::json::Value;
use datumesh_http::keydoc::with_declaration;

const A: &str = "mesh-a.example";
const FROM: &str = "2020-01-01T00:00:00.000000Z";
const PRICE_SIG: &str =
    r#"{"args":{"item":{"type":"string","valid":false}},"order":["item"],"returns":{"type":"number","unit":"EUR"}}"#;

fn restricted() -> String {
    format!("https://{A}/licences/restricted")
}

fn with_tax() -> String {
    format!("{A}/with_tax")
}

/// A mesh with `price(item)` under the restricted licence for bolt, nut, screw, and `with_tax` over it declared (open from FROM).
async fn mesh() -> Node {
    let a = Node::start(A, |_| {}).await;
    a.stored(&format!("{A}/price"), PRICE_SIG);
    let k = a.key.clone();
    for item in ["bolt", "nut", "screw"] {
        a.put_value_licensed(&k, &format!("{A}/price"), &args(&[("item", s(item))]), n("100"), T1, &restricted());
    }
    a.formula(&with_tax(), &format!("{A}/price(item: item) * 1.2"), PRICE_SIG);
    a.declare(&with_tax(), &restricted(), FROM);
    a
}

/// The key document written on a SECOND connection to the store: the entry open from FROM closed at `to`, or (`to` None) an entry
/// opened from `from`. The mesh's process is not told.
fn record(a: &Node, from: &str, to: Option<&str>) {
    let second = bl(|| a.db.store(2));
    bl(|| {
        let doc = second.namespace(A).unwrap().unwrap().keydoc;
        let (doc, _) = with_declaration(A, &doc, &with_tax(), &restricted(), from, to).unwrap();
        second.put_namespace(A, &doc, &now()).unwrap();
    })
}

async fn until(t: &str) {
    while now().as_str() <= t {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
}

struct Seen {
    status: u16,
    outcome: String,
    receipt: Option<Vec<u8>>,
}

async fn cell(a: &Node, item: &str) -> Seen {
    let r = a.get(&format!("/cell/{A}/with_tax?item={item}")).await;
    let receipt = r.json().get("receipt").map(|v| v.to_jcs());
    Seen { status: r.status, outcome: r.outcome(), receipt }
}

fn show(label: &str, s: &Seen) {
    eprintln!(
        "licence_closed: {label}: {} {}{}",
        s.status,
        s.outcome,
        if s.receipt.is_some() { " (with a receipt)" } else { "" }
    );
}

fn finish(wrong: Vec<String>) {
    for w in &wrong {
        eprintln!("licence_closed: WRONG: {w}");
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The T of a case: `ms` ahead.
fn ahead(ms: i64) -> String {
    plus(&now(), ms * 1000)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_figure_made_before_the_close_answers_after_it_with_the_same_receipt() {
    let mut wrong = Vec::new();
    let a = mesh().await;
    let t = ahead(2500);
    record(&a, FROM, Some(&t));
    let before = cell(&a, "bolt").await;
    show("bolt before T", &before);
    if before.outcome != "ok" {
        wrong.push(format!("setup: bolt before T is {}", before.outcome));
    }
    until(&t).await;
    let after = cell(&a, "bolt").await;
    show("bolt after T", &after);
    if after.outcome != "ok" || after.receipt != before.receipt || after.receipt.is_none() {
        wrong.push(format!("bolt after T: {} {} (want ok with the same receipt)", after.status, after.outcome));
    }
    // A fresh read of the store, past the mesh's own memo: the key document as it stands says the same.
    let again = cell(&a, "bolt").await;
    if again.receipt != before.receipt {
        wrong.push("bolt asked twice after T: not the same receipt".into());
    }
    finish(wrong);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_cell_after_the_close_is_unlicensed_without_a_restart() {
    let mut wrong = Vec::new();
    let a = mesh().await;
    let t = ahead(3000);
    record(&a, FROM, Some(&t));
    let bolt = cell(&a, "bolt").await;
    show("bolt before T", &bolt);
    // A sibling answered just before T.
    until(&plus(&t, -400_000)).await;
    let nut = cell(&a, "nut").await;
    show("nut just before T (a sibling)", &nut);
    if nut.outcome != "ok" {
        wrong.push(format!("setup: nut just before T is {}", nut.outcome));
    }
    until(&t).await;
    let screw = cell(&a, "screw").await;
    show("screw after T (a new cell)", &screw);
    if (screw.status, screw.outcome.as_str()) != (403, "unlicensed") || screw.receipt.is_some() {
        wrong.push(format!("screw after T: {} {} (want 403 unlicensed)", screw.status, screw.outcome));
    }
    // The batch with an old and a new cell: the old answers, the new is refused (a second sibling, never made, is the new one).
    let body = serde_json::json!([format!("{A}/with_tax?item=bolt"), format!("{A}/with_tax?item=screw")]);
    let r = a.post("/cells", serde_json::to_vec(&body).unwrap()).await;
    eprintln!("licence_closed: batch after T: {} {}", r.status, r.text());
    let items = r.json();
    let outcomes: Vec<String> = items
        .as_array()
        .map(|v| {
            v.iter()
                .map(|e| {
                    e.get("envelope").and_then(|e| e.get("outcome")).and_then(Value::as_str).unwrap_or("?").to_string()
                })
                .collect()
        })
        .unwrap_or_default();
    if outcomes != ["ok", "unlicensed"] {
        wrong.push(format!("the batch after T gives {outcomes:?}, want [ok, unlicensed]"));
    }
    finish(wrong);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_the_close_a_changed_input_makes_the_figure_unlicensed_never_the_old_one() {
    let mut wrong = Vec::new();
    let a = mesh().await;
    let t = ahead(2500);
    record(&a, FROM, Some(&t));
    let before = cell(&a, "bolt").await;
    show("bolt before T", &before);
    until(&t).await;
    let k = a.key.clone();
    a.put_value_licensed(&k, &format!("{A}/price"), &args(&[("item", s("bolt"))]), n("200"), &now(), &restricted());
    let after = cell(&a, "bolt").await;
    show("bolt after T, its input changed", &after);
    if (after.status, after.outcome.as_str()) != (403, "unlicensed") {
        wrong.push(format!(
            "bolt after the change: {} {} (want 403 unlicensed, never ok or stale)",
            after.status, after.outcome
        ));
    }
    if after.receipt.is_some() && after.receipt == before.receipt {
        wrong.push("bolt after the change: the old receipt is served".into());
    }
    finish(wrong);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn opened_again_from_a_later_start_a_new_cell_is_made() {
    let mut wrong = Vec::new();
    let a = mesh().await;
    let t = ahead(2000);
    record(&a, FROM, Some(&t));
    let bolt = cell(&a, "bolt").await;
    until(&t).await;
    let between = cell(&a, "nut").await;
    show("nut between T and T2", &between);
    if between.outcome != "unlicensed" {
        wrong.push(format!("nut between T and T2: {} (want unlicensed)", between.outcome));
    }
    let t2 = now();
    record(&a, &t2, None);
    until(&plus(&t2, 100_000)).await;
    let nut = cell(&a, "nut").await;
    show("nut after T2", &nut);
    match nut.receipt.as_deref().map(|r| datumesh_core::Receipt::from_json(r).unwrap()) {
        Some(r) if nut.outcome == "ok" => {
            if r.issued() < t2.as_str() {
                wrong.push(format!("nut after T2 has issued {} before T2 {t2}", r.issued()));
            }
        }
        _ => wrong.push(format!("nut after T2: {} {} (want ok; the refusal remembered?)", nut.status, nut.outcome)),
    }
    let old = cell(&a, "bolt").await;
    if old.outcome != "ok" || old.receipt != bolt.receipt {
        wrong.push(format!("bolt after T2: {} (want ok, the same receipt)", old.outcome));
    }
    finish(wrong);
}
