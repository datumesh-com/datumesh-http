//! The FIRST question that has to fetch a cell of another mesh gives that cell's value (SPEC 5.5, 9.6). The fault, found on 28 December
//! 2026 with a store that records at the system clock, as the mesh's program sets it: the version fetched during a question was recorded
//! after the question's arrival, and the question was answered as of its arrival. So the first answer was `not_covered`, and after a
//! change on the other mesh, the lifetime over, it was the old value as `ok`; the second question was right. Now a question that names no
//! `asof` and for which something was fetched is answered as of an instant after the recording. NOT compiled or run by me.
//!
//! The world: B records `c(k)` = 10; on A `plain` = c, `above` = plain, `part(k)` = c over a listed id, `total` = the sum of that list,
//! `both` = c * 1000 + plain, which reads c by two ways. The store of A has a recording clock in every test.
//!
//! 1. every way in that can fetch, each in a world of its own: with nothing held the first answer is right, and so is the second; c
//!    becomes 99 on B, the lifetime passes: the first answer is the new one, and so is the second. A receipt's `asof` is not before its
//!    `tx`, and its `tx` is that of the version it rests on; a calculation and a scenario give the same again as of the instant they name;
//! 2. a question that names an `asof` is answered as of it, as before: what was recorded here later is not in it, fetched or not;
//! 3. B changes all the time and nothing is held for longer than a question: every question ends, and its answer has the two reads of
//!    c at one instant;
//! 4. a list of B's RECORDED cells is not read here, by a calculation as by a cell: refused, never a sum of the rows that are held.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use datumesh_store::{PgStore, PoolOptions};
use serde_json::{json, Value};

const A: &str = "mesh-a.example";
const B: &str = "mesh-b.example";
const NUM: &str =
    r#"{"args":{"k":{"type":"string","valid":false}},"order":["k"],"returns":{"type":"number","unit":"1"}}"#;
/// `part(k)`, whose one id is listed.
const PART: &str = r#"{"args":{"k":{"extent":["x"],"type":"string","valid":false}},"order":["k"],"returns":{"type":"number","unit":"1"}}"#;
const TX1: &str = "2026-03-02T09:00:00.000000Z";
const TX3: &str = "2026-03-04T09:00:00.000000Z";

fn put(m: &Node, f: &str, v: &str, tx: &str) {
    m.put_value(f, &args(&[("k", s("x"))]), n(v), tx);
}

/// A and B, c = 10 on B, nothing of c held on A; a cell fetched is current for `lifetime`.
async fn world(lifetime: Duration) -> (Node, Node) {
    // No limit of requests at B: test 3 asks it more often than a mesh allows, and a 429 there is a `stale` here.
    let b = Node::start(B, |c| c.rate.enabled = false).await;
    b.stored(&format!("{B}/c"), NUM);
    put(&b, &format!("{B}/c"), "10", TX1);
    let b_base = b.base.clone();
    let db = Arc::new(TestDb::migrated());
    let options = PoolOptions::new().max_size(40).recording_clock(Arc::new(now));
    let store = Arc::new(bl(|| PgStore::connect_with(&db.url(), options).unwrap()));
    let a = Node::start_on_store(
        Setup { db: Some(db), ..Setup::new(A) },
        store,
        |c| {
            c.peers.insert(B.into(), b_base);
            c.ttl.current = lifetime;
            c.ttl.binding = Duration::from_secs(1);
            c.rate.enabled = false;
            c.budget = Duration::from_secs(60);
        },
        |x| x,
    )
    .await;
    let m = a.mesh.clone();
    tokio::task::spawn_blocking(move || m.foreign().ensure_name(&format!("{B}/c")).unwrap()).await.unwrap();
    a.stored(&format!("{A}/b"), NUM);
    put(&a, &format!("{A}/b"), "1", TX1);
    a.formula(&format!("{A}/plain"), &format!("{B}/c(k: k) * 1"), NUM);
    a.formula(&format!("{A}/above"), &format!("{A}/plain(k: k) + 0"), NUM);
    a.formula(&format!("{A}/part"), &format!("{B}/c(k: k) * 1"), PART);
    a.formula(&format!("{A}/total"), &format!("sum({A}/part(k: *)) + {A}/b(k: k) * 0"), NUM);
    a.formula(&format!("{A}/both"), &format!("{B}/c(k: k) * 1000 + {A}/plain(k: k)"), NUM);
    (a, b)
}

/// The call of `f` at x.
fn call(f: &str) -> String {
    format!(r#"{f}(k: "x")"#)
}

fn js(r: &Resp) -> Value {
    serde_json::from_slice(&r.body).unwrap_or(Value::Null)
}

/// A way to ask.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// `/cell` of this function, with the query's end.
    Cell(&'static str, &'static str, &'static str),
    /// The page of the list `part`.
    Page,
    /// A batch: a figure, B's cell, the figure above.
    Cells,
    /// A calculation over this function; with the checks asked.
    Calc(&'static str, &'static str, bool),
    WhatIf,
}

/// The value of an envelope with a receipt, which rests on the version of `tx`; anything else as it came.
fn of_envelope(status: u64, v: &Value, tx: &str) -> String {
    let r = &v["receipt"];
    let (Some(value), Some(t), Some(asof)) = (r["value"].as_str(), r["tx"].as_str(), r["asof"].as_str()) else {
        return format!("{status} {v}");
    };
    if (status, v["outcome"].as_str()) != (200, Some("ok")) || t != tx || asof < t {
        return format!("{status} {}: {value}, tx {t}, asof {asof}, resting on {tx}", v["outcome"]);
    }
    value.to_string()
}

async fn post(a: &Node, path: &str, body: &Value) -> Resp {
    a.post(path, serde_json::to_vec(body).unwrap()).await
}

/// Asks by `way`; the version of c that the answer should rest on is of `tx`. The answer's value, or what came instead.
async fn ask(a: &Node, way: Way, tx: &str) -> String {
    match way {
        Way::Cell(host, f, more) => {
            let r = a.get(&format!("/cell/{host}/{f}?k=x{more}")).await;
            let v = js(&r);
            if v.get("checks").is_some() != more.contains("dm_checks") {
                return format!("the checks are there when asked, and only then: {v}");
            }
            of_envelope(r.status.into(), &v, tx)
        }
        Way::Page => {
            let r = a.get(&format!("/slice/{A}/part?k=*")).await;
            let v = js(&r);
            match v["members"].as_array().map(Vec::as_slice) {
                Some([one]) => of_envelope(r.status.into(), one, tx),
                _ => format!("{} {v}", r.status),
            }
        }
        Way::Cells => {
            let items = json!([call(&format!("{A}/plain")), call(&format!("{B}/c")), call(&format!("{A}/above"))]);
            let v = js(&post(a, "/cells", &items).await);
            let all: Vec<String> = v
                .as_array()
                .unwrap_or_else(|| panic!("no array: {v}"))
                .iter()
                .map(|i| of_envelope(i["status"].as_u64().unwrap_or(0), &i["envelope"], tx))
                .collect();
            if all.len() == 3 && all.iter().all(|x| *x == all[0]) {
                all[0].clone()
            } else {
                all.join(" | ")
            }
        }
        Way::Calc(host, f, checks) => {
            let mut body = json!({"formula": format!("{} + 0", call(&format!("{host}/{f}")))});
            if checks {
                body["checks"] = json!(true);
            }
            let r = post(a, "/x/calc", &body).await;
            let v = js(&r);
            if r.status == 200 && v.get("checks").is_some() != checks {
                return format!("the checks are there when asked, and only then: {v}");
            }
            again_as_of(a, "/x/calc", body, r.status, &v, &v).await
        }
        Way::WhatIf => {
            // A change that the figure does not read: what it gives is c as it is.
            let given = json!([{"cell": call(&format!("{A}/b")), "value": {"type": "number", "value": "3"}}]);
            let body = json!({"cell": call(&format!("{A}/above")), "overrides": given});
            let r = post(a, "/whatif", &body).await;
            let v = js(&r);
            again_as_of(a, "/whatif", body, r.status, &v, &v["scenario"]).await
        }
    }
}

/// The value of `said`, an answer without a receipt that names the instant it is of: asked again as of that instant, it is the same.
async fn again_as_of(a: &Node, path: &str, mut body: Value, status: u16, v: &Value, said: &Value) -> String {
    let (Some(value), Some(asof)) = (said["value"].as_str(), said["asof"].as_str()) else {
        return format!("{status} {v}");
    };
    body["asof"] = json!(asof);
    let then = js(&post(a, path, &body).await);
    let then_value = then.get("scenario").unwrap_or(&then)["value"].as_str().unwrap_or("none");
    if then_value != value {
        return format!("{value} as of {asof}, and as of that instant {then_value}: {then}");
    }
    value.to_string()
}

/// 1. The whole history of one way.
async fn first_answers(way: Way, before: &str, after: &str) {
    let (a, b) = world(Duration::from_secs(1)).await;
    let mut wrong = Vec::new();
    for (when, tx, want) in [("nothing held", TX1, before), ("c changed, the lifetime over", TX3, after)] {
        if tx == TX3 {
            put(&b, &format!("{B}/c"), "99", TX3);
            tokio::time::sleep(Duration::from_millis(1300)).await;
        }
        for which in ["the first answer", "the second"] {
            let got = ask(&a, way, tx).await;
            if got != want {
                wrong.push(format!("{when}, {which}: {got}, not {want}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{way:?}:\n{}", wrong.join("\n"));
}

macro_rules! ways {
    ($($name:ident: $way:expr, $before:literal, $after:literal;)*) => {
        $(#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn $name() {
            first_answers($way, $before, $after).await;
        })*
    };
}

ways! {
    a_cell_of_the_other_mesh: Way::Cell(B, "c", ""), "10", "99";
    a_figure_over_it: Way::Cell(A, "plain", ""), "10", "99";
    a_figure_two_levels_above: Way::Cell(A, "above", ""), "10", "99";
    a_figure_over_a_list: Way::Cell(A, "total", ""), "10", "99";
    a_figure_that_reads_it_by_two_ways: Way::Cell(A, "both", ""), "10010", "99099";
    a_figure_with_the_checks_asked: Way::Cell(A, "plain", "&dm_checks=1"), "10", "99";
    the_page_of_a_list: Way::Page, "10", "99";
    a_batch: Way::Cells, "10", "99";
    a_calculation_over_the_cell: Way::Calc(B, "c", false), "10", "99";
    a_calculation_over_a_figure: Way::Calc(A, "above", false), "10", "99";
    a_calculation_with_the_checks_asked: Way::Calc(A, "plain", true), "10", "99";
    a_scenario: Way::WhatIf, "10", "99";
}

/// 2. A named `asof` is the instant of the answer. Before c was recorded here there is nothing, whether this question fetches it or an
/// earlier one did; between the recording of 10 and that of 99 it is 10, also when 99 is there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_that_names_an_asof_is_answered_as_of_it() {
    let (a, b) = world(Duration::from_secs(1)).await;
    let at = |t: &str| format!("/cell/{A}/plain?k=x&asof={t}");
    let nothing_yet = now();
    for which in ["fetching", "held"] {
        let r = a.get(&at(&nothing_yet)).await;
        let v = js(&r);
        assert_eq!((r.status, v["outcome"].as_str()), (404, Some("not_covered")), "{which}: {v}");
        assert!(v.get("fault").is_none(), "{which}: {v}");
    }
    assert_eq!(ask(&a, Way::Cell(A, "plain", ""), TX1).await, "10");
    let ten = now();
    put(&b, &format!("{B}/c"), "99", TX3);
    tokio::time::sleep(Duration::from_millis(1300)).await;
    for which in ["99 not fetched yet", "again"] {
        let r = a.get(&at(&ten)).await;
        assert_eq!(of_envelope(r.status.into(), &js(&r), TX1), "10", "{which}");
    }
    assert_eq!(ask(&a, Way::Cell(A, "plain", ""), TX3).await, "99");
    let r = a.get(&at(&ten)).await;
    assert_eq!(of_envelope(r.status.into(), &js(&r), TX1), "10", "99 is held, and later");
    let r = a.get(&at(&nothing_yet)).await;
    assert_eq!(r.status, 404, "{}", r.text());
}

/// 3. B changes every few milliseconds, and what is fetched is current for no time at all, so that each question fetches again. `both`
/// reads c twice, directly and through `plain`: v * 1000 + v, never two versions in one answer. When B is quiet, the first answer is
/// the last value.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn when_the_other_mesh_goes_on_changing_each_question_ends_with_one_instant() {
    let (a, b) = world(Duration::ZERO).await;
    const CHANGES: i64 = 200;
    let c = format!("{B}/c");
    let changes = async {
        for i in 1..=CHANGES {
            put(&b, &c, &(100 + i).to_string(), &plus(TX3, i));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let questions = async {
        for i in 0..20 {
            let path = format!("/cell/{A}/both?k=x");
            let r = tokio::time::timeout(Duration::from_secs(20), a.get(&path)).await;
            let r = r.unwrap_or_else(|_| panic!("question {i} does not end"));
            let v = js(&r);
            assert_eq!((r.status, v["outcome"].as_str()), (200, Some("ok")), "question {i}: {v}");
            let value: i64 = v["receipt"]["value"].as_str().unwrap().parse().unwrap();
            assert_eq!(value / 1000, value % 1000, "question {i}: two versions of c in one answer: {v}");
        }
    };
    tokio::join!(changes, questions);
    let last = 100 + CHANGES;
    let r = a.get(&format!("/cell/{A}/both?k=x")).await;
    assert_eq!(js(&r)["receipt"]["value"], json!((last * 1001).to_string()), "{}", r.text());
}

/// 4. B has c at x and at y, 10 and 20, and only x is held here. The whole list, the rows by their value, the list at the keys of rows
/// of A, and `otherwise` around the list: `E_INPUT_UNAVAILABLE` as a cell and as a calculation. Before, the calculation gave 10.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_list_of_the_other_meshs_recorded_cells_is_refused_and_no_sum_of_those_held() {
    let (a, b) = world(Duration::from_secs(60)).await;
    b.put_value(&format!("{B}/c"), &args(&[("k", s("y"))]), n("20"), TX1);
    assert_eq!(ask(&a, Way::Cell(A, "plain", ""), TX1).await, "10", "x is held");
    let lists = [
        format!("sum({B}/c(k: *))"),
        format!("sum(where({B}/c(k: *), 10))"),
        format!("sum(for_each({B}/c(k: *), where({A}/b(k: *), 1)))"),
        format!("otherwise(sum({B}/c(k: *)), 7)"),
    ];
    for (i, list) in lists.iter().enumerate() {
        a.formula(&format!("{A}/list{i}"), &format!("{list} + {A}/b(k: k) * 0"), NUM);
        let cell = a.get(&format!("/cell/{A}/list{i}?k=x")).await;
        let by_text = post(&a, "/x/calc", &json!({ "formula": list })).await;
        for (way, r) in [("a cell", cell), ("a calculation", by_text)] {
            let v = js(&r);
            assert_eq!(
                (r.status, v["outcome"].as_str(), v["error"].as_str()),
                (503, Some("error"), Some("E_INPUT_UNAVAILABLE")),
                "{way}: {list}: {v}"
            );
        }
    }
}
