//! A list of a worked-out function with a member that has no value (SPEC 15.12, the table of what `otherwise` catches; 15.13): one
//! formula has one answer, however it is asked: as a cell, as a calculation by its text (`/x/calc`), or in the test run of a function.
//! Written from the specification before the source, NOT compiled or run here.
//!
//! The world: `src(id)` recorded, A = 1, B = 2, C = 0, E = 5, nothing at D; `log(id, n)` recorded, without a row. Over it, each with
//! its ids listed:
//!
//! | function | ids | its members |
//! |---|---|---|
//! | `good` = 10 / src | A, B | 10, 5 |
//! | `div` = 10 / src | A, B, C | 10, 5, a division by zero |
//! | `miss` = 10 / src | A, B, D | 10, 5, nothing recorded |
//! | `dom` = sqrt(src - 1) | A, B, C | 0, 1, the root of a number below 0 |
//! | `hollow` = the least of no rows | A, B | `E_FORMULA_EMPTY`, twice |
//! | `stops` = 10 / src, or a stop at 0 | A, B, C | 10, 5, the stop |
//! | `both` = 10 / src, or a stop at 5 | C, E | a division by zero, then the stop |
//! | `can` = 10 / src, or a stop at 99 | A, C | 10, a division by zero; it can stop and does not |
//! | `healed` = otherwise(div, 7) | A, B, C | 10, 5, a division by zero: it is not caught where it happens |
//! | `above` = sum(div(*)) + src | A, B | a list in a list: both absent |
//! | `filled` = otherwise(sum(div(*)), 7) + src | A, B | 8, 9 |
//! | `over` = otherwise(sum(stops(*)), 7) + src | A, B | the stop of `stops` at C, twice |
//!
//! 1. every formula of the table [`cases`], asked as a cell, by its text and as the test of a function: the same value, or the same
//!    status, fault and stop; as of an instant too, and with the checks asked;
//! 2. at publish, a test that expects the member's own fault of the list is a failing test;
//! 3. the checks of what was read on the way to a list that failed count, the same in the two ways;
//! 4. what is no absence stays what it is: a member the reader may not have, a cycle, a cell of another mesh that cannot be reached.
//!
//! Red on the source before the change: 1, 2 and 3 (a member's own code came out of a list), and 4 where it says so.

#[path = "common/calculus.rs"]
mod calculus;
#[path = "common/checks_world.rs"]
mod checks_world;
mod common;
#[path = "common/crworld.rs"]
mod crworld;

use calculus::{fault, formula_line, num, reading_sig, run_checked, serve_runs, site_cell, test_line, Reply};
use checks_world as w;
use common::lite::{Lite, NOW};
use common::pub031::{function_line, run, write};
use common::readpath::{serve_lite, Served};
use common::Node;
use datumesh_store::Store;
use serde_json::{json, Value};

const PFX: &str = "mesh-test.datumesh.com/scratch_lists";
const TEXT: &str = "The source is nought: ask src";
const RET: &str = r#"{"type":"number","unit":"1"}"#;
/// After the publish and before the mesh's now.
const PASSED: &str = "2026-11-15T18:00:00.000000Z";

const DIV_ZERO: &str = "E_FORMULA_DIV_ZERO";
const ABSENT: &str = "E_FORMULA_ABSENT";

fn at(f: &str) -> String {
    format!("{PFX}/{f}")
}

/// `f(id)` over the ids listed, or over any when there are none.
fn id_sig(ids: &[&str]) -> String {
    let extent = if ids.is_empty() { String::new() } else { format!(r#""extent":{},"#, json!(ids)) };
    format!(r#"{{"args":{{"id":{{{extent}"type":"string","valid":false}}}},"order":["id"],"returns":{RET}}}"#)
}

fn scale_sig() -> String {
    format!(r#"{{"args":{{"scale":{{"type":"number","unit":"1","valid":false}}}},"order":["scale"],"returns":{RET}}}"#)
}

/// The signature of a case's function: one that counts returns its number in `count`.
fn case_sig(formula: &str) -> String {
    let sig = scale_sig();
    if formula.contains("count(") {
        sig.replace(RET, r#"{"type":"number","unit":"count"}"#)
    } else {
        sig
    }
}

fn src_cell(id: &str, v: &str) -> String {
    calculus::cell_line(&at("src"), json!({"id": {"type": "string", "value": id}}), v)
}

fn world_lines() -> Vec<String> {
    let src = format!("{}(id: id)", at("src"));
    let ten = format!("10 / {src}");
    let sum = |f: &str| format!("sum({}(id: *))", at(f));
    let log_sig = format!(
        r#"{{"args":{{"id":{{"type":"string","valid":false}},"n":{{"type":"number","unit":"1","valid":false}}}},"order":["id","n"],"returns":{RET}}}"#
    );
    let mut v = vec![function_line(&at("src"), &id_sig(&[]), None), function_line(&at("log"), &log_sig, None)];
    v.extend([("A", "1"), ("B", "2"), ("C", "0"), ("E", "5")].map(|(id, x)| src_cell(id, x)));
    let stop_at = |x: &str| format!("if {src} = {x} then stop(\"{TEXT}\") else {ten}");
    let functions: [(&str, String, &[&str]); 13] = [
        ("free", ten.clone(), &[]),
        ("good", ten.clone(), &["A", "B"]),
        ("div", ten.clone(), &["A", "B", "C"]),
        ("miss", ten.clone(), &["A", "B", "D"]),
        ("dom", format!("sqrt({src} - 1)"), &["A", "B", "C"]),
        ("hollow", format!("min({}(id: id, n: *))", at("log")), &["A", "B"]),
        ("stops", stop_at("0"), &["A", "B", "C"]),
        ("both", stop_at("5"), &["C", "E"]),
        ("can", stop_at("99"), &["A", "C"]),
        ("healed", format!("otherwise({}(id: id), 7)", at("div")), &["A", "B", "C"]),
        ("above", format!("{} + {src}", sum("div")), &["A", "B"]),
        ("filled", format!("otherwise({}, 7) + {src}", sum("div")), &["A", "B"]),
        ("over", format!("otherwise({}, 7) + {src}", sum("stops")), &["A", "B"]),
    ];
    v.extend(functions.iter().map(|(f, body, ids)| formula_line(&at(f), body, &id_sig(ids), None)));
    v
}

/// What a formula gives.
#[derive(Clone, Copy, Debug)]
enum Want {
    Value(&'static str),
    /// `not_covered` with this fault.
    Fault(&'static str),
    /// The stop of this function at this id.
    Stop(&'static str, &'static str),
}
use Want::{Fault, Stop, Value as Is};

/// The formulas, `{f}` a function of the world, and what each gives.
fn cases() -> Vec<(String, Want)> {
    let table = [
        // None fails.
        ("sum({good}(id: *))", Is("15")),
        ("otherwise(sum({good}(id: *)), 7)", Is("15")),
        // One divides by zero.
        ("sum({div}(id: *))", Fault(ABSENT)),
        ("count({div}(id: *))", Fault(ABSENT)),
        ("otherwise(sum({div}(id: *)), 7)", Is("7")),
        ("otherwise(count({div}(id: *)), 7)", Is("7")),
        ("otherwise(min({div}(id: *)), 7)", Is("7")),
        ("otherwise(at({div}(id: *), \"A\"), 7)", Is("7")),
        // The member alone, and beside a good list: that fault, which nothing catches there.
        ("{div}(id: \"C\")", Fault(DIV_ZERO)),
        ("otherwise({div}(id: \"C\"), 7)", Fault(DIV_ZERO)),
        ("otherwise(sum({good}(id: *)) + {div}(id: \"C\"), 7)", Fault(DIV_ZERO)),
        // The first fault in the order of evaluation.
        ("sum({div}(id: *)) + {div}(id: \"C\")", Fault(ABSENT)),
        ("otherwise(sum({div}(id: *)) + {div}(id: \"C\"), 7)", Is("7")),
        // One is absent: a recorded cell that is not there.
        ("sum({miss}(id: *))", Fault(ABSENT)),
        ("otherwise(sum({miss}(id: *)), 7)", Is("7")),
        // Other faults of a member.
        ("sum({dom}(id: *))", Fault(ABSENT)),
        ("otherwise(sum({dom}(id: *)), 7)", Is("7")),
        ("{hollow}(id: \"A\")", Fault("E_FORMULA_EMPTY")),
        ("otherwise({hollow}(id: \"A\"), 7)", Is("7")),
        ("sum({hollow}(id: *))", Fault(ABSENT)),
        ("otherwise(sum({hollow}(id: *)), 7)", Is("7")),
        // One stops: the stop, whatever is around it, and also when another member failed before it.
        ("sum({stops}(id: *))", Stop("stops", "C")),
        ("otherwise(sum({stops}(id: *)), 7)", Stop("stops", "C")),
        ("sum({both}(id: *))", Stop("both", "E")),
        ("otherwise(sum({both}(id: *)), 7)", Stop("both", "E")),
        // It can stop, and does not.
        ("sum({can}(id: *))", Fault(ABSENT)),
        ("otherwise(sum({can}(id: *)), 7)", Is("7")),
        // `otherwise` inside: around the member it catches no division, around the list below it does.
        ("sum({healed}(id: *))", Fault(ABSENT)),
        ("otherwise(sum({healed}(id: *)), 7)", Is("7")),
        ("sum({filled}(id: *))", Is("17")),
        // A list in a list.
        ("{above}(id: \"A\")", Fault(ABSENT)),
        ("otherwise({above}(id: \"A\"), 7)", Is("7")),
        ("sum({above}(id: *))", Fault(ABSENT)),
        ("otherwise(sum({above}(id: *)), 7)", Is("7")),
        ("sum({over}(id: *))", Stop("stops", "C")),
        ("otherwise(sum({over}(id: *)), 7)", Stop("stops", "C")),
        // The cells at the keys of another list.
        ("sum(for_each({free}(id: *), filter({src}(id: *), v -> v > 0)))", Is("17")),
        ("sum(for_each({free}(id: *), filter({src}(id: *), v -> v < 3)))", Fault(ABSENT)),
        ("otherwise(sum(for_each({free}(id: *), filter({src}(id: *), v -> v < 3))), 7)", Is("7")),
    ];
    table.into_iter().map(|(text, want)| (named(text), want)).collect()
}

/// The text with each `{f}` as the full name.
fn named(text: &str) -> String {
    text.replace('{', &format!("{PFX}/")).replace('}', "")
}

/// What the test line of a function expects.
fn expected(want: Want) -> Value {
    match want {
        Is(v) => num(v),
        Fault(code) => fault(code),
        Stop(..) => json!({"fault": "E_FORMULA_STOP", "text": TEXT}),
    }
}

/// An answer as one line: a value alone, or the status, the outcome and the fault or the error, and the stop.
fn said(status: u16, v: &Value) -> String {
    if status == 200 {
        // A calculation's members stand at the top or under `calculation`.
        let of = v.get("receipt").or_else(|| v.get("calculation")).unwrap_or(v);
        return of["value"].as_str().unwrap_or_else(|| panic!("no value: {v}")).to_string();
    }
    let code = v.get("fault").or_else(|| v.get("error")).and_then(Value::as_str).unwrap_or("-");
    let stop = v.get("stop").map(|s| {
        let cell = s["cell"].as_str().unwrap_or("no cell");
        format!(" ({} at {cell})", s["text"].as_str().unwrap_or("no text"))
    });
    let stop = stop.unwrap_or_default();
    format!("{status} {} {code}{stop}", v["outcome"].as_str().unwrap_or("-"))
}

fn wanted(want: Want) -> String {
    match want {
        Is(v) => v.to_string(),
        Fault(code) => format!("404 not_covered {code}"),
        Stop(f, id) => format!(r#"404 not_covered E_FORMULA_STOP ({TEXT} at {}(id: "{id}"))"#, at(f)),
    }
}

async fn calc(m: &Served, body: &Value) -> Reply {
    m.post_raw("/x/calc", serde_json::to_vec(body).unwrap()).await
}

/// The member `checks` of an answer, of a cell or of a calculation.
fn checks_of(v: &Value) -> Option<&Value> {
    v.get("checks").or_else(|| v.get("calculation").and_then(|c| c.get("checks")))
}

fn finish(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The world and, for each case, the function `q<n>(scale)` = the formula * scale.
async fn asked_world(label: &str) -> Served {
    let mut lines = world_lines();
    for (i, (f, _)) in cases().iter().enumerate() {
        lines.push(formula_line(&at(&format!("q{i}")), &format!("({f}) * scale"), &case_sig(f), None));
    }
    serve_lite(label, &lines, None, w::at_ease).await
}

// ---- 1. one formula, one answer ------------------------------------------------------------------------------------------------

/// As a cell and by its text: now, as of an instant, and now again (the cell is kept by then).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cell_and_a_calculation_give_the_same() {
    let m = asked_world("lf-two-ways").await;
    let mut wrong = Vec::new();
    for (i, (f, want)) in cases().into_iter().enumerate() {
        let want = wanted(want);
        for asof in [None, Some(PASSED), None] {
            let query = asof.map(|a| format!("&asof={a}")).unwrap_or_default();
            let cell = m.get_any(&format!("/cell/{}?scale=1{query}", at(&format!("q{i}")))).await;
            let mut body = json!({"formula": format!("({f}) * 1")});
            if let Some(a) = asof {
                body["asof"] = json!(a);
            }
            let by_text = calc(&m, &body).await;
            for (way, r) in [("a cell", cell), ("a calculation", by_text)] {
                let got = said(r.status, &r.json);
                if got != want {
                    wrong.push(format!("{way}, as of {asof:?}: {f}: {got}, not {want}"));
                }
            }
        }
    }
    finish(wrong);
}

/// With the checks asked it is the same answer, and in this world without checks a figure says that it has none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_the_checks_asked_it_is_the_same() {
    let m = asked_world("lf-checks").await;
    let none = w::said([0; 4], &[]);
    let mut wrong = Vec::new();
    for (i, (f, want)) in cases().into_iter().enumerate() {
        let checks = matches!(want, Is(_)).then_some(&none);
        let want = wanted(want);
        let cell = m.get_any(&w::asking(&format!("/cell/{}?scale=1", at(&format!("q{i}"))))).await;
        let by_text = calc(&m, &json!({"formula": format!("({f}) * 1"), "checks": true})).await;
        for (way, r) in [("a cell", cell), ("a calculation", by_text)] {
            let got = said(r.status, &r.json);
            if got != want || checks_of(&r.json) != checks {
                wrong.push(format!("{way}: {f}: {got} with {:?}, not {want} with {checks:?}", checks_of(&r.json)));
            }
        }
    }
    finish(wrong);
}

/// As the test of a function, whose expectation is the answer of the cell: every one passes.
#[test]
fn the_test_run_of_a_function_gives_the_same() {
    let lite = Lite::new("lf-tests");
    let mut lines = world_lines();
    for (i, (f, want)) in cases().into_iter().enumerate() {
        let q = at(&format!("q{i}"));
        lines.push(formula_line(&q, &format!("({f}) * scale"), &case_sig(&f), None));
        lines.push(test_line(&q, &format!("{q}(scale: 1)"), None, None, expected(want)));
    }
    // Without the public rule: the results are kept, and no file is refused for them.
    let file = write(&lite, "all.jsonl", &lines);
    run(&lite, &file, NOW).unwrap_or_else(|e| panic!("{e}"));
    let mut wrong = Vec::new();
    for (i, (f, want)) in cases().into_iter().enumerate() {
        let hash = crworld::fn_hash(&lite, &at(&format!("q{i}")));
        let rows = lite.store.function_tests(&hash).unwrap();
        assert_eq!(rows.len(), 1, "{f}");
        if rows[0].last_result.as_deref() != Some("pass") {
            wrong.push(format!("{f}: {:?} {:?}, wanted {want:?}", rows[0].last_result, rows[0].last_detail));
        }
    }
    finish(wrong);
}

// ---- 2. at publish ---------------------------------------------------------------------------------------------------------------

/// The rule of a public mesh: a test that expects the member's own fault of the list is a failing test, and one that expects what
/// the cell gives is none.
#[test]
fn a_test_that_expects_the_members_own_fault_of_a_list_fails() {
    let q = at("total");
    let guarded = named("otherwise(sum({div}(id: *)), 7)");
    for (label, body, expect, failing) in [
        ("lf-pub-own", named("sum({div}(id: *))"), fault(DIV_ZERO), Some("got E_FORMULA_ABSENT")),
        ("lf-pub-own-guarded", guarded.clone(), fault(DIV_ZERO), Some("got 7")),
        ("lf-pub-absent", named("sum({div}(id: *))"), fault(ABSENT), None),
        ("lf-pub-guarded", guarded, num("7"), None),
    ] {
        let lite = Lite::new(label);
        run(&lite, &write(&lite, "world.jsonl", &world_lines()), NOW).unwrap_or_else(|e| panic!("{label}: {e}"));
        let lines = [
            formula_line(&q, &format!("({body}) * scale"), &scale_sig(), None),
            test_line(&q, &format!("{q}(scale: 1)"), None, None, expect),
        ];
        let said = match run_checked(&lite, &write(&lite, "total.jsonl", &lines), NOW) {
            Ok(_) => "published".to_string(),
            Err(e) => e.to_string(),
        };
        match failing {
            Some(got) => assert!(said.contains("E_TESTS_FAILING") && said.contains(got), "{label}: {said}"),
            // It may still miss other tests of the rule; what counts here is that this one holds.
            None => assert!(!said.contains("E_TESTS_FAILING"), "{label}: {said}"),
        }
    }
}

// ---- 3. the checks of the way ------------------------------------------------------------------------------------------------------

/// The books of `checks_world.rs`: `ratio(account, day)` = the movement of the day / what the bank says. Of the account 2000 the bank
/// has 0 on the second day: the list ends there, with the movements of two days on the way (explained, agreed). Of the account 1200 the
/// fourth day has no statement: all four days are on the way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_checks_of_what_was_read_before_a_list_failed_count_in_both_ways() {
    let m = w::world("lf-checks-way").await;
    let of_day = |f: &str| format!("{}(account: account, day: day)", w::at(f));
    let ratio = format!("{} / {}", of_day("ledger/movement"), of_day("ledger/bank"));
    let list = |account: &str| format!("otherwise(sum({}(account: {account}, day: *)), 0)", w::at("ratio"));
    w::feed(
        &m,
        &[
            crworld::formula_line(&w::at("ratio"), &ratio, &w::day_sig(RET).to_string()),
            crworld::formula_line(&w::at("ratios"), &list("account"), &w::account_sig().to_string()),
        ],
        "2026-11-15T12:00:02.000000Z",
    );
    for (account, checks) in [("2000", w::said([1, 1, 0, 0], &[])), ("1200", w::of_1200())] {
        let cell = m.get_any(&w::asking(&w::cell("ratios", &format!("account={account}")))).await;
        let by_text = calc(&m, &json!({"formula": list(&format!("\"{account}\"")), "checks": true})).await;
        for (way, r) in [("a cell", cell), ("a calculation", by_text)] {
            assert_eq!(said(r.status, &r.json), "0", "{way}, {account}: {}", w::text(&r));
            assert_eq!(checks_of(&r.json), Some(&checks), "{way}, {account}: {}", w::text(&r));
        }
    }
}

// ---- 4. what is no absence -----------------------------------------------------------------------------------------------------------

/// A calculation asks the mesh's rule for each cell it reads: a member that rests on a cell this reader may not have is refused as a
/// whole, and is no absence to fill. The reader who may gets the answer of the cell.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_the_reader_may_not_have_is_a_refusal_and_not_the_fallback() {
    let policy = format!(r#"{{"{}":{{"principals":["alice"]}}}}"#, at("src"));
    let m = serve_lite("lf-policy", &world_lines(), None, |c| {
        w::at_ease(c);
        c.policy = datumesh_http::config::Policy::from_json(policy.as_bytes()).unwrap();
        c.api_keys.insert_hash(
            &datumesh_core::sha256_hex(common::ALICE.as_bytes()),
            datumesh_http::apikeys::Principal { id: "alice".into(), per_minute: None },
        );
    })
    .await;
    for f in ["good", "div", "miss", "stops"] {
        let formula = named(&format!("otherwise(sum({{{f}}}(id: *)), 7)"));
        let r = calc(&m, &json!({ "formula": formula })).await;
        assert_eq!((r.status, r.json["outcome"].as_str()), (403, Some("unlicensed")), "{f}: {}", w::text(&r));
    }
    let body = json!({"formula": named("otherwise(sum({div}(id: *)), 7)")});
    let url = format!("{}/x/calc", m.base);
    let token = format!("Bearer {}", common::ALICE);
    let r = m.http.post(url).header("authorization", token).json(&body).send().await.unwrap();
    let status = r.status().as_u16();
    let v: Value = serde_json::from_slice(&r.bytes().await.unwrap()).unwrap();
    assert_eq!(said(status, &v), "7", "alice may read src (red before the change): {v}");
}

/// A failure of the mesh is not caught by a list: a cycle below a member, asked as a cell and by its text.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cycle_below_a_member_is_the_failure_and_not_the_fallback() {
    let (a, b, q, reading) = (at("wheel"), at("back"), at("q"), at("reading"));
    let site_sig = format!(
        r#"{{"args":{{"site":{{"extent":["N"],"type":"string","valid":false}}}},"order":["site"],"returns":{RET}}}"#
    );
    let guarded = format!("otherwise(sum({a}(site: *)), 7)");
    let first = vec![
        function_line(&reading, &reading_sig(), None),
        site_cell(&reading, "N", "10"),
        formula_line(&a, &format!("{reading}(site: site)"), &site_sig, None),
        formula_line(&b, &format!("{a}(site: site) + 1"), &site_sig, None),
        formula_line(&q, &format!("({guarded}) * scale"), &scale_sig(), None),
    ];
    // `wheel` is bound again and reads `back`, which reads it.
    let then = vec![formula_line(&a, &format!("{b}(site: site)"), &site_sig, None)];
    let runs = [("2026-11-01T00:00:00.000000Z", first), ("2026-11-12T00:00:00.000000Z", then)];
    let m = serve_runs("lf-cycle", &runs, None).await;
    let cell = m.get_any(&format!("/cell/{q}?scale=1")).await;
    let by_text = calc(&m, &json!({"formula": format!("({guarded}) * 1")})).await;
    for (way, r) in [("a cell", cell), ("a calculation", by_text)] {
        assert_eq!(said(r.status, &r.json), "503 error E_EVAL_UNAVAILABLE", "{way}: {}", w::text(&r));
        assert!(r.json["cycle"]["path"].is_array(), "{way}: {}", w::text(&r));
    }
}

const A: &str = "mesh-a.example";
const B: &str = "mesh-b.example";
const TX: &str = "2026-03-02T09:00:00.000000Z";

/// A reads B: `many(k)` over the ids x and y = B's recorded `c(k)` * 1, and `safe(scale)` = `otherwise(sum(many(k: *)), 7) * scale`.
async fn two_meshes() -> (Node, Node) {
    let sig = |extent: &str| {
        format!(r#"{{"args":{{"k":{{{extent}"type":"string","valid":false}}}},"order":["k"],"returns":{RET}}}"#)
    };
    let b = Node::start(B, |_| {}).await;
    b.stored(&format!("{B}/c"), &sig(""));
    for (k, v) in [("x", "10"), ("y", "20")] {
        b.put_value(&format!("{B}/c"), &common::args(&[("k", common::s(k))]), common::n(v), TX);
    }
    let base = b.base.clone();
    let a = Node::start(A, |c| {
        c.peers.insert(B.into(), base);
    })
    .await;
    let m = a.mesh.clone();
    tokio::task::spawn_blocking(move || m.foreign().ensure_name(&format!("{B}/c")).unwrap()).await.unwrap();
    a.formula(&format!("{A}/many"), &format!("{B}/c(k: k) * 1"), &sig(r#""extent":["x","y"],"#));
    a.formula(&format!("{A}/safe"), &format!("({}) * scale", guarded_many()), &scale_sig());
    (a, b)
}

fn guarded_many() -> String {
    format!("otherwise(sum({A}/many(k: *)), 7)")
}

async fn both_ways(a: &Node) -> [(&'static str, String); 2] {
    let cell = a.get(&format!("/cell/{A}/safe?scale=1")).await;
    let body = json!({"formula": format!("({}) * 1", guarded_many())});
    let by_text = a.post("/x/calc", serde_json::to_vec(&body).unwrap()).await;
    [("a cell", cell), ("a calculation", by_text)]
        .map(|(way, r)| (way, said(r.status, &serde_json::from_slice(&r.body).unwrap_or(Value::Null))))
}

/// Cells of another mesh that are held here: the same value in both ways.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_list_over_another_meshs_cells_gives_the_same() {
    let (a, _b) = two_meshes().await;
    for (way, got) in both_ways(&a).await {
        assert_eq!(got, "30", "{way}");
    }
}

/// The other mesh cannot be reached and nothing of it is held: not known, which is no absence, so never the fallback. (Expected red
/// before the change for the calculation: it reads what is held, and takes what is not for absent.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_of_a_mesh_that_cannot_be_reached_is_not_the_fallback() {
    let (a, mut b) = two_meshes().await;
    b.stop().await;
    for (way, got) in both_ways(&a).await {
        assert_eq!(got, "502 error E_FOREIGN_UNAVAILABLE", "{way}");
    }
}
