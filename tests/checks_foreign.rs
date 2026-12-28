//! The checks beside a figure over another mesh's cells (SPEC 16.10 "Another mesh's figures", "Older programs", 9.6; provisional;
//! BRIEF-checks.md). Written from the specification before the source, NOT compiled or run here. PostgreSQL, two meshes as
//! `foreign_new_way.rs` makes them. B has the books of `common/checks_world.rs`, one row to a day; A reads them, through a stand that
//! notes each question for checks and, where it plays an older mesh, lets B see a reserved name it does not know, so that B refuses
//! it as such a mesh does.
//!
//! On A: the class `sheet` (key `account`) with `line()` = B's balance, checked by the recorded `signed`; `two(account)` = B's balance
//! and B's movement of the third day; `slip(account, day)` = B's recorded statement; `rate(quarter)` = what is recorded as filed there,
//! which has a check there, and `all()` the sum of a thousand of them.
//!
//! 1. what B says is added to what A knows, its calls as B names them, with one question for each cell; it is asked again;
//! 2. a mesh that refuses the parameter, one that is down: one `not_checked` for the function, never agreed, and the figure is given;
//! 3. a thousand recorded cells of which nothing is known count once; where B answers, each is said;
//! 4. a recorded function that no check there is for counts nothing, and is not asked about;
//! 5. a B that did not look at everything, and one that may not tell A.

#[path = "common/calculus.rs"]
mod calculus;
#[path = "common/checks_world.rs"]
mod checks_world;
mod common;
#[path = "common/crworld.rs"]
mod crworld;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use checks_world as w;
use checks_world::{js, said, D3, N3};
use common::*;
use datumesh_http::Config;
use serde_json::{json, Value};

const A: &str = "mesh-a.example";
const B: &str = "mesh-b.example";
const N4: &str = "2026-03-05T09:00:00.000000Z";
const STR: &str = r#"{"type":"string","valid":false}"#;
const NUM: &str = r#"{"type":"number","unit":"1"}"#;

// ---- the stand before B ---------------------------------------------------------------------------------------------------------

struct Stand {
    base: String,
    /// Each question for checks that came: its path and its body.
    asked: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Stand {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Stand {
    /// The questions since the last time.
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

/// Hands every request on to `to`; `older`: with a reserved name that `to` does not know in the place of the question.
async fn stand(to: &str, older: bool) -> Stand {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (http, to, log) = (client(), to.to_string(), asked.clone());
    let app = axum::Router::new().fallback(move |req: axum::extract::Request| {
        let (http, to, log) = (http.clone(), to.clone(), log.clone());
        async move {
            let (parts, body) = req.into_parts();
            let mut path = parts.uri.path_and_query().map_or("/".to_string(), |p| p.as_str().to_string());
            let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
            let mut body = String::from_utf8(body.to_vec()).expect("the meshes send text");
            if path.contains("dm_checks") || body.contains("dm_checks") {
                log.lock().unwrap().push(format!("{path} {body}"));
                if older {
                    path = path.replace("dm_checks", "dm_others");
                    body = body.replace("dm_checks", "dm_others");
                }
            }
            let sent = http.request(parts.method, format!("{to}{path}")).header("content-type", "application/json");
            let builder = axum::http::Response::builder();
            match sent.body(body).send().await {
                Ok(r) => {
                    let kind = r.headers().get("content-type").cloned();
                    let kind = kind.unwrap_or(axum::http::HeaderValue::from_static("application/json"));
                    let status = r.status();
                    let bytes = r.bytes().await.unwrap_or_default();
                    builder.status(status).header("content-type", kind).body(axum::body::Body::from(bytes)).unwrap()
                }
                Err(_) => builder.status(502).body(axum::body::Body::empty()).unwrap(),
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Stand { base, asked, task }
}

// ---- the two meshes -----------------------------------------------------------------------------------------------------------------

fn at_ease(c: &mut Config) {
    c.budget = Duration::from_secs(120);
    c.rate.enabled = false;
}

/// B with its books, the stand, and A over it. `lifetime`: of a current cell on A.
async fn world(older: bool, lifetime: u64, b_cfg: impl FnOnce(&mut Config)) -> (Node, Node, Stand) {
    let b = Node::start(B, |c| {
        b_cfg(c);
        at_ease(c);
    })
    .await;
    w::books_on(&b);
    let front = stand(&b.base, older).await;
    let base = front.base.clone();
    let a = Node::start(A, |c| {
        at_ease(c);
        c.peers.insert(B.into(), base);
        c.ttl.current = Duration::from_secs(lifetime);
        c.ttl.binding = Duration::from_secs(lifetime);
    })
    .await;
    let (na, nb) = (w::ns_of(A), w::ns_of(B));
    for f in ["ledger/balance", "ledger/movement", "ledger/bank", "vat/filed"] {
        let (m, name) = (a.mesh.clone(), format!("{nb}/{f}"));
        tokio::task::spawn_blocking(move || m.foreign().ensure_name(&name).unwrap()).await.unwrap();
    }
    let line = w::formula(&format!("{nb}/ledger/balance(account: account) * 1"), w::account_sig());
    let methods = vec![("line", line), ("signed", w::stored(w::account_sig_of("\"string\"")))];
    let sheet =
        w::class_line(&format!("{na}/sheet"), Some("account"), None, methods, Some(json!({"line": ["signed"]})));
    let quarter = r#"{"extent":{"hi":"1000","lo":"1"},"type":"number","unit":"1","valid":false}"#;
    let formula =
        |f: &str, source: String, sig: Value| crworld::formula_line(&format!("{na}/{f}"), &source, &sig.to_string());
    let day = r#"{"type":"date","valid":false}"#;
    let lines = [
        sheet,
        formula(
            "two",
            format!("{nb}/ledger/balance(account: account) + {nb}/ledger/movement(account: account, day: {D3})"),
            w::account_sig(),
        ),
        formula(
            "slip",
            format!("{nb}/ledger/bank(account: account, day: day) * 1"),
            w::sig(&[("account", STR), ("day", day)], NUM),
        ),
        formula(
            "rate",
            format!(r#"{nb}/vat/filed(company: "1200", quarter: quarter) * 1"#),
            w::sig(&[("quarter", quarter)], NUM),
        ),
    ];
    w::publish_on(&a, &lines, N3);
    // A formula over a function of the same file is given in the next.
    let all = formula("all", format!("sum({na}/rate(quarter: *))"), w::sig(&[], NUM));
    let signed = w::line(&na, "sheet/signed", &[("account", "string", "1200")], ("string", "agreed"), w::OPEN);
    w::publish_on(&a, &[all, signed], N4);
    (a, b, front)
}

fn cell(f: &str, query: &str) -> String {
    format!("/cell/{}/{f}?{query}", w::ns_of(A))
}

fn third_day() -> String {
    w::day_call(&w::ns_of(B), "ledger/bank_agrees", "1200", D3)
}

async fn says(a: &Node, path: &str, value: &str, checks: &Value, what: &str) -> Resp {
    let r = a.get(&format!("{path}{}dm_checks=1", if path.ends_with('?') { "" } else { "&" })).await;
    let v = js(&r);
    assert_eq!((r.status, v["receipt"]["value"].as_str()), (200, Some(value)), "{what}: {path}: {}", r.text());
    assert_eq!(&v["checks"], checks, "{what}: {path}: {}", r.text());
    assert!(!r.header("cache-control").unwrap_or_default().contains("public"), "{what}: for this reader only");
    r
}

async fn value(a: &Node, path: &str, want: &str) {
    let r = a.get(path).await;
    assert_eq!(js(&r)["receipt"]["value"].as_str(), Some(want), "{path}: {}", r.text());
    assert!(js(&r).get("checks").is_none(), "{path}: not asked: {}", r.text());
}

// ---- 1. B says -------------------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_other_mesh_says_is_added_as_it_says_it() {
    let (a, b, front) = world(false, 1, |_| {}).await;
    let line = cell("sheet/line", "account=1200");
    value(&a, &line, "1557").await;
    assert!(front.take().is_empty(), "nobody asked for checks, and B is not asked for them");
    says(&a, &line, "1557", &said([2, 1, 1, 1], &[third_day()]), "A's own and B's four").await;
    let asked = front.take();
    assert_eq!(asked.len(), 1, "one cell of B is on the way, and what is below it is B's to say: {asked:?}");
    assert!(asked[0].contains("balance") && !asked[0].contains("movement"), "{asked:?}");
    // Two cells of B, one below the other: the day is told by both, and named once.
    says(&a, &cell("two", "account=1200"), "2757", &said([1, 1, 2, 1], &[third_day()]), "two cells").await;
    assert_eq!(front.take().len(), 2, "one question for each cell");
    // The checks change there, and the figure does not.
    w::publish_on(&b, &[w::bank(&w::ns_of(B), "1200", D3, "1200")], N4);
    tokio::time::sleep(Duration::from_millis(1300)).await;
    says(&a, &line, "1557", &said([3, 1, 0, 1], &[]), "the statement changed there").await;
    // The other ways to ask.
    let item = format!(r#"{}/sheet/line(account: "1200")"#, w::ns_of(A));
    let r = a.post("/cells", serde_json::to_vec(&json!([format!("{item}?dm_checks=1"), item])).unwrap()).await;
    let v = js(&r);
    assert_eq!(v[0]["envelope"]["checks"], said([3, 1, 0, 1], &[]), "{}", r.text());
    assert!(v[1]["envelope"].get("checks").is_none(), "{}", r.text());
    let r = a.post("/x/calc", serde_json::to_vec(&json!({"formula": item, "checks": true})).unwrap()).await;
    let v = js(&r);
    let got = v.get("calculation").and_then(|c| c.get("checks")).unwrap_or(&v["checks"]);
    assert_eq!(*got, said([3, 1, 0, 1], &[]), "a calculation: {}", r.text());
}

// ---- 2. B does not say -------------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_mesh_that_refuses_the_question_is_not_checked_and_the_figure_is_given() {
    let (a, _b, front) = world(true, 3600, |_| {}).await;
    let line = cell("sheet/line", "account=1200");
    // The first question of all, so that the figure is fetched with it.
    says(&a, &line, "1557", &said([1, 0, 0, 1], &[]), "A's own, and B is not known").await;
    assert!(front.take().len() <= 1, "at most one question for a cell");
    says(&a, &line, "1557", &said([1, 0, 0, 1], &[]), "again").await;
    // Two functions of B: each counts once.
    says(&a, &cell("two", "account=1200"), "2757", &said([0, 0, 0, 2], &[]), "two functions").await;
    value(&a, &line, "1557").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mesh_that_is_down_is_not_checked_and_the_figure_is_given() {
    let (a, mut b, front) = world(false, 3600, |_| {}).await;
    let line = cell("sheet/line", "account=1200");
    value(&a, &line, "1557").await;
    b.stop().await;
    drop(front);
    // The figure is held, and nothing is known of B's checks: least of all that all agree.
    let r = a.get(&format!("{line}&dm_checks=1")).await;
    let v = js(&r);
    assert_eq!((r.status, v["receipt"]["value"].as_str()), (200, Some("1557")), "{}", r.text());
    assert_eq!(v["checks"], said([1, 0, 0, 1], &[]), "B is down: {}", r.text());
    value(&a, &line, "1557").await;
}

// ---- 3 and 4. recorded cells ----------------------------------------------------------------------------------------------------------------

/// `n` quarters filed on B: 0, as the box is without a sale, but for the third, the fifth and the seventh.
fn filed(b: &Node, n: u32) {
    let of = |q: u32| if [3, 5, 7].contains(&q) { "2" } else { "0" };
    let lines: Vec<String> = (1..=n).map(|q| w::filed(&w::ns_of(B), "1200", &q.to_string(), of(q))).collect();
    w::publish_on(b, &lines, N3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thousand_recorded_cells_of_which_nothing_is_known_count_once() {
    let (a, b, front) = world(true, 3600, |_| {}).await;
    filed(&b, 1000);
    let all = format!("/cell/{}/all?", w::ns_of(A));
    says(&a, &all, "6", &said([0, 0, 0, 1], &[]), "a thousand cells of one function").await;
    assert!(front.take().len() <= 1000, "at most one question for each cell");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thousand_recorded_cells_whose_checks_the_other_mesh_says() {
    let (a, b, front) = world(false, 3600, |_| {}).await;
    filed(&b, 1000);
    let call = |q: u32| format!(r#"{}/vat/as_filed(company: "1200", quarter: {q})"#, w::ns_of(B));
    let want = said([997, 0, 3, 0], &[call(3), call(5), call(7)]);
    says(&a, &format!("/cell/{}/all?", w::ns_of(A)), "6", &want, "each is said").await;
    assert!(front.take().len() <= 1000, "at most one question for each cell");
    says(&a, &cell("rate", "quarter=2"), "0", &said([1, 0, 0, 0], &[]), "one of them").await;
}

/// B's class says that `movement` has a check, and `bank` has none: a recorded cell of it counts nothing, and B is not asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recorded_function_without_a_check_there_counts_nothing_and_is_not_asked_about() {
    let (a, _b, front) = world(false, 3600, |_| {}).await;
    let slip = cell("slip", &format!("account=1200&day={D3}"));
    says(&a, &slip, "1250", &said([0; 4], &[]), "a recorded cell without a check").await;
    let asked = front.take();
    assert!(asked.is_empty(), "its class there has no check for it: {asked:?}");
}

// ---- 5. B says less ----------------------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mesh_that_did_not_look_at_everything_makes_the_answer_unfinished() {
    let (a, b, _front) = world(false, 3600, |c| *c = w::limited(B, 1)).await;
    let there = js(&b.get(&format!("/cell/{}/ledger/balance?account=1200&dm_checks=1", w::ns_of(B))).await);
    assert_eq!(there["checks"]["unfinished"], true, "the premise: {there}");
    let r = a.get(&format!("{}&dm_checks=1", cell("sheet/line", "account=1200"))).await;
    let v = js(&r);
    let c = &v["checks"];
    assert_eq!(c["unfinished"], true, "{}", r.text());
    let word = if c["not_agreed"] == 0 { "not_checked" } else { "not_agreed" };
    assert_eq!(c["status"], word, "a part never agrees: {}", r.text());
    assert_eq!(c["agreed"], there["checks"]["agreed"].as_u64().unwrap() + 1, "A's own is there: {}", r.text());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mesh_that_may_not_tell_is_not_checked_and_names_nothing() {
    let (a, _b, _front) = world(false, 3600, |c| {
        let rule = format!(r#"{{"{}/ledger/bank_agrees":{{"principals":["alice"]}}}}"#, w::ns_of(B));
        c.policy = datumesh_http::config::Policy::from_json(rule.as_bytes()).unwrap();
    })
    .await;
    let r = says(&a, &cell("sheet/line", "account=1200"), "1557", &said([1, 0, 0, 4], &[]), "four withheld").await;
    assert!(!r.text().contains("bank_agrees"), "{}", r.text());
}
