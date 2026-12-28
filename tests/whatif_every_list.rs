//! `POST /whatif`: a what-if reaches every list its cells belong to (row 15 of 28 December 2026; BRIEF-row-15-what-if.md with "Forms
//! settled at 16:05 UTC", DESIGN-what-if-every-list.md; provisional; SPEC 5.9). Written from the brief before the source, not
//! compiled or run here. The engine's own cases and the random test are in datumesh-engine `tests/whatif_every_list*.rs`.
//!
//! World: `takings(day, id)` recorded, one cell of 100 on 2025-01-11 (r1); `all()` the sum of all, `between(from, to)` of a range of
//! days, `on_day(d)` of one day, `last(id, d)` the last takings of an id up to a day. Beside it `doc(id)`, the document of a row, and
//! `doc_date(doc)`: `followed(d)` counts the rows whose document has the date, and `grouped(doc)` sums `fee(id)` by document.
//!
//! The forms: with `cells` an item has, beside `envelope`, `request` and `status`, a member `not_recorded`: the canonical calls of the
//! cells that are given a value and are not recorded, in the order written, the varied cell of `solve` last; exactly ten and
//! `not_recorded_total` beside them when there are more; absent when there is none, and beside a `scenario` only. With `cell` the
//! header `datumesh-not-recorded` has their number, absent when there is none. The envelope is that of 5.9 and says nothing of it. The
//! mesh document has the top-level member `"whatif_rule": "as_if_recorded"`.
//!
//! In the place of `whatif_lists_missed.rs`, which held the old rule, its member and its header.

#[path = "common/calculus.rs"]
mod calculus;
mod common;

use calculus::*;
use common::lite::HOST;
use common::pub031::{function_line, snapshot};
use common::readpath::*;
use common::ALICE;
use serde_json::{json, Value};

const TAK: &str = "mesh-test.datumesh.com/scratch_ev/takings";
const ALL: &str = "mesh-test.datumesh.com/scratch_ev/all";
const BETW: &str = "mesh-test.datumesh.com/scratch_ev/between";
const ON_DAY: &str = "mesh-test.datumesh.com/scratch_ev/on_day";
const LAST: &str = "mesh-test.datumesh.com/scratch_ev/last";
const DOC: &str = "mesh-test.datumesh.com/scratch_ev/doc";
const DOC_DATE: &str = "mesh-test.datumesh.com/scratch_ev/doc_date";
const FEE: &str = "mesh-test.datumesh.com/scratch_ev/fee";
const FOLLOWED: &str = "mesh-test.datumesh.com/scratch_ev/followed";
const GROUPED: &str = "mesh-test.datumesh.com/scratch_ev/grouped";
const R1_DAY: &str = "2025-01-11";
const R2_DAY: &str = "2025-02-15";

const NUM1: &str = r#"{"type":"number","unit":"1"}"#;
const COUNT: &str = r#"{"type":"number","unit":"count"}"#;

/// A signature: the arguments in order, each a name and a type.
fn sig(args: &[(&str, &str)], returns: &str) -> String {
    let decls: Vec<String> = args.iter().map(|(k, ty)| format!(r#""{k}":{{"type":"{ty}","valid":false}}"#)).collect();
    let order: Vec<String> = args.iter().map(|(k, _)| format!("\"{k}\"")).collect();
    format!(r#"{{"args":{{{}}},"order":[{}],"returns":{returns}}}"#, decls.join(","), order.join(","))
}

/// The recorded cell of one string argument.
fn row(function: &str, arg: &str, key: &str, ty: &str, value: &str) -> String {
    json!({"cell": {"fn": function, "args": {arg: {"type": "string", "value": key}}}, "licence": "CC0-1.0",
        "summary": "Synthetic test data.", "value": {"type": ty, "value": value}})
    .to_string()
}

fn lines() -> Vec<String> {
    let formula =
        |f: &str, body: String, args: &[(&str, &str)], ret: &str| formula_line(f, &body, &sig(args, ret), None);
    vec![
        function_line(TAK, &sig(&[("day", "date"), ("id", "string")], NUM1), None),
        function_line(DOC, &sig(&[("id", "string")], "\"string\""), None),
        function_line(DOC_DATE, &sig(&[("doc", "string")], "\"date\""), None),
        function_line(FEE, &sig(&[("id", "string")], NUM1), None),
        cell_line(
            TAK,
            json!({"day": {"type": "date", "value": R1_DAY}, "id": {"type": "string", "value": "r1"}}),
            "100",
        ),
        row(DOC, "id", "a", "string", "A1"),
        row(DOC, "id", "b", "string", "B1"),
        row(DOC_DATE, "doc", "A1", "date", R1_DAY),
        row(DOC_DATE, "doc", "B1", "date", R1_DAY),
        row(FEE, "id", "a", "number", "5"),
        row(FEE, "id", "b", "number", "7"),
        formula(ALL, format!("sum({TAK}(day: *, id: *))"), &[], NUM1),
        formula(BETW, format!("sum({TAK}(day: [from .. to], id: *))"), &[("from", "date"), ("to", "date")], NUM1),
        formula(ON_DAY, format!("sum({TAK}(day: d, id: *))"), &[("d", "date")], NUM1),
        formula(LAST, format!("last_before({TAK}(day: *, id: id), d)"), &[("id", "string"), ("d", "date")], NUM1),
        formula(
            FOLLOWED,
            format!("count(filter(follow({DOC}(id: *), {DOC_DATE}(doc: *)), x -> x = d))"),
            &[("d", "date")],
            COUNT,
        ),
        formula(GROUPED, format!("at(group({FEE}(id: *), {DOC}(id: *), sum), doc)"), &[("doc", "string")], NUM1),
    ]
}

async fn mesh(label: &str) -> Served {
    let m = serve_lite(label, &lines(), None, |c| c.rate.enabled = false).await;
    // The first request opens the store: `snapshot` compares its files.
    m.raw("/health").await;
    m
}

fn all_call() -> String {
    format!("{ALL}()")
}

fn between_call() -> String {
    format!("{BETW}(from: 2025-01-01, to: 2025-12-31)")
}

fn on_day_call(d: &str) -> String {
    format!("{ON_DAY}(d: {d})")
}

/// The canonical call of a cell of `takings`.
fn tak(day: &str, id: &str) -> String {
    format!(r#"{TAK}(day: {day}, id: "{id}")"#)
}

fn r1() -> String {
    tak(R1_DAY, "r1")
}

fn r2() -> String {
    tak(R2_DAY, "r2")
}

fn tak_cell(m: &Served, day: &str, id: &str) -> Value {
    cell_json(m, TAK, &[("day", "date", day), ("id", "string", id)])
}

fn open_list() -> String {
    format!("{TAK}(day: *, id: *)")
}

fn day_list(day: &str) -> String {
    format!("{TAK}(day: {day}, id: *)")
}

fn given(cells: &[(String, &str)]) -> Value {
    cells.iter().map(|(c, v)| json!({"cell": c, "value": num(v)})).collect()
}

fn value(cell: String, v: &str) -> Value {
    json!({"cell": cell, "value": num(v)})
}

fn listed(list: String, add: &[(String, &str)], remove: &[String]) -> Value {
    json!({"slice": list, "add": given(add), "remove": remove})
}

fn members(list: String, cells: &[(String, &str)]) -> Value {
    json!({"slice": list, "members": given(cells)})
}

/// `POST /whatif` with the header `datumesh-not-recorded`.
async fn post(m: &Served, body: &Value) -> (Reply, Option<String>) {
    post_as(m, body, None).await
}

/// The same with a reader's key.
async fn post_as(m: &Served, body: &Value, token: Option<&str>) -> (Reply, Option<String>) {
    let mut b = m
        .http
        .post(format!("{}/whatif", m.base))
        .header("content-type", "application/json")
        .body(serde_json::to_vec(body).unwrap());
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let r = b.send().await.unwrap();
    let status = r.status().as_u16();
    assert!(r.headers().get("datumesh-lists-missed").is_none(), "the header of the old rule is gone");
    let header = r.headers().get("datumesh-not-recorded").map(|h| h.to_str().unwrap().to_string());
    let body = r.bytes().await.unwrap().to_vec();
    let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (Reply { status, body, json }, header)
}

/// The value of a scenario, or the outcome and the code of what is none.
fn said(envelope: &Value) -> String {
    match envelope["outcome"].as_str() {
        Some("scenario") => envelope["scenario"]["value"].as_str().unwrap().to_string(),
        other => {
            let code = envelope["fault"].as_str().or(envelope["error"].as_str()).unwrap_or("no code");
            format!("{}: {code}", other.unwrap_or("no outcome"))
        }
    }
}

/// Each figure under the change, by `cells` in both orders and by `cell`: what it says, and the cells that are new as `new` has them,
/// all of them; the single body is the item's envelope and says nothing of the new cells.
async fn says(m: &Served, overrides: &Value, want: &[(String, &str)], new: &[String], what: &str) {
    let before = snapshot(&m.lite);
    let mut order: Vec<&(String, &str)> = want.iter().collect();
    for _ in 0..2 {
        let texts: Vec<&String> = order.iter().map(|(c, _)| c).collect();
        let (r, _) = post(m, &json!({"cells": texts, "asof": MESH_NOW, "overrides": overrides})).await;
        assert_eq!(r.status, 200, "{what}: {}", r.json);
        let items = r.json.as_array().unwrap_or_else(|| panic!("{what}: an array: {}", r.json));
        assert_eq!(items.len(), order.len(), "{what}");
        for ((call, value), item) in order.iter().zip(items) {
            assert_eq!(said(&item["envelope"]), *value, "{what}: {call}: {item}");
            let scenario = item["envelope"]["outcome"] == "scenario";
            names(item, if scenario { new } else { &[] }, &format!("{what}: {call}"));
            // The single question.
            let (one, header) = post(m, &json!({"cell": call, "asof": MESH_NOW, "overrides": overrides})).await;
            assert_eq!(json!(one.status), item["status"], "{what}: {call}");
            assert_eq!(one.json, item["envelope"], "{what}: {call}: the body is the item's envelope");
            let count = (scenario && !new.is_empty()).then(|| new.len().to_string());
            assert_eq!(header, count, "{what}: {call}: the header counts the new cells");
            assert!(!String::from_utf8_lossy(&one.body).contains("not_recorded"), "{what}: {call}: {}", one.json);
        }
        order.reverse();
    }
    assert_eq!(snapshot(&m.lite), before, "{what}: a scenario writes nothing");
}

/// The members of an item, exactly, and the new cells it names.
fn names(item: &Value, new: &[String], what: &str) {
    let mut want = json!({"envelope": item["envelope"], "request": item["request"], "status": item["status"]});
    if !new.is_empty() {
        want["not_recorded"] = json!(new[..new.len().min(10)]);
    }
    if new.len() > 10 {
        want["not_recorded_total"] = json!(new.len());
    }
    assert_eq!(*item, want, "{what}");
}

// ---- the rule --------------------------------------------------------------------------------------------------------------------

/// Written under one list or another, under two, as a value alone or in a member set: in every list, and the same answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_row_that_comes_is_in_every_list() {
    let m = mesh("ev-come").await;
    let want = [
        (all_call(), "140"),
        (between_call(), "140"),
        (on_day_call(R2_DAY), "40"),
        (on_day_call(R1_DAY), "100"),
        (format!("{BETW}(from: 2025-03-01, to: 2025-12-31)"), "0"),
        (format!(r#"{LAST}(id: "r2", d: 2025-03-01)"#), "40"),
        (r2(), "40"),
    ];
    let row = [(r2(), "40")];
    let changes = [
        ("under the list of all", json!([listed(open_list(), &row, &[])])),
        ("under its day", json!([listed(day_list(R2_DAY), &row, &[])])),
        ("a value alone", json!([value(r2(), "40")])),
        ("under two lists", json!([listed(open_list(), &row, &[]), listed(day_list(R2_DAY), &row, &[])])),
        ("in a member set", json!([members(open_list(), &[(r2(), "40"), (r1(), "100")])])),
    ];
    for (what, overrides) in &changes {
        says(&m, overrides, &want, &[r2()], what).await;
    }
    let after = m.get(&format!("/cell/{ALL}")).await;
    assert_eq!(after["receipt"]["value"], "100", "never a fact: {after}");
}

/// Gone from every list, and without a value read alone; nothing is new.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_row_that_goes_is_gone_from_every_list() {
    let m = mesh("ev-go").await;
    let want = [
        (all_call(), "0"),
        (between_call(), "0"),
        (on_day_call(R1_DAY), "0"),
        (format!(r#"{LAST}(id: "r1", d: 2025-03-01)"#), "not_covered: E_FORMULA_ABSENT"),
        (r1(), "not_covered: no code"),
    ];
    for (what, overrides) in [
        ("under the list of all", json!([listed(open_list(), &[], &[r1()])])),
        ("under its day", json!([listed(day_list(R1_DAY), &[], &[r1()])])),
        ("left out of a member set", json!([members(day_list(R1_DAY), &[])])),
    ] {
        says(&m, &overrides, &want, &[], what).await;
    }
}

/// A member set for one list, seen from the others, and a value of a recorded cell: not new.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_set_is_seen_from_the_other_lists() {
    let m = mesh("ev-members").await;
    let want = [(all_call(), "7"), (on_day_call(R1_DAY), "0"), (on_day_call(R2_DAY), "7"), (between_call(), "7")];
    says(&m, &json!([members(open_list(), &[(r2(), "7")])]), &want, &[r2()], "r2 in the place of r1").await;
    let want = [(all_call(), "7"), (on_day_call(R1_DAY), "7")];
    says(&m, &json!([members(day_list(R1_DAY), &[(r1(), "7")])]), &want, &[], "r1 with another value").await;
}

/// `follow` and `group` read whole lists: of links, of what they lead to, and of what is summed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn follow_and_group_see_the_rows_that_come_and_go() {
    let m = mesh("ev-follow").await;
    let text = |cell: &str, ty: &str, v: &str| json!({"cell": cell, "value": {"type": ty, "value": v}});
    let doc = |id: &str| format!(r#"{DOC}(id: "{id}")"#);
    let fee = |id: &str| format!(r#"{FEE}(id: "{id}")"#);
    let followed = |d: &str| format!("{FOLLOWED}(d: {d})");
    let grouped = |d: &str| format!(r#"{GROUPED}(doc: "{d}")"#);
    // A third row on document A1.
    let come = json!([text(&doc("c"), "string", "A1"), value(fee("c"), "100")]);
    let want = [(followed(R1_DAY), "3"), (grouped("A1"), "105"), (grouped("B1"), "7")];
    says(&m, &come, &want, &[doc("c"), fee("c")], "a row comes").await;
    // Row b goes, its fee too.
    let gone =
        json!([listed(format!("{DOC}(id: *)"), &[], &[doc("b")]), listed(format!("{FEE}(id: *)"), &[], &[fee("b")]),]);
    let want = [(followed(R1_DAY), "1"), (grouped("A1"), "5")];
    says(&m, &gone, &want, &[], "a row goes").await;
    // Another document, not recorded, with a date of its own.
    let new_doc = format!(r#"{DOC_DATE}(doc: "C1")"#);
    let moved = json!([text(&doc("a"), "string", "C1"), text(&new_doc, "date", R2_DAY)]);
    let want = [(followed(R1_DAY), "1"), (followed(R2_DAY), "1"), (grouped("C1"), "5")];
    says(&m, &moved, &want, &[new_doc], "a row moves to a new document").await;
}

// ---- contradictions ------------------------------------------------------------------------------------------------------------------

/// Refused in both orders; with `cells` the refusal is of the whole, one envelope.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_what_if_that_contradicts_itself_is_refused_whole() {
    const TWO: &str = "E_CANON_ARG_DUPLICATE";
    const MEMBER: &str = "E_SLICE_MEMBER";
    let m = mesh("ev-contra").await;
    let cases = [
        ("two values", value(r2(), "1"), value(r2(), "2"), TWO),
        ("a value and another added", value(r2(), "1"), listed(open_list(), &[(r2(), "2")], &[]), TWO),
        (
            "two values under two lists",
            listed(open_list(), &[(r2(), "1")], &[]),
            listed(day_list(R2_DAY), &[(r2(), "2")], &[]),
            TWO,
        ),
        ("a value and another in a member set", value(r1(), "1"), members(open_list(), &[(r1(), "2")]), TWO),
        ("a value, and removed", value(r1(), "1"), listed(open_list(), &[], &[r1()]), MEMBER),
        ("a value, and left out of a member set", value(r2(), "1"), members(open_list(), &[(r1(), "1")]), MEMBER),
        (
            "removed, and in a member set",
            listed(day_list(R1_DAY), &[], &[r1()]),
            members(open_list(), &[(r1(), "1")]),
            MEMBER,
        ),
    ];
    for (what, one, other, code) in cases {
        for overrides in [json!([one, other]), json!([other, one])] {
            for body in [
                json!({"cell": all_call(), "overrides": overrides}),
                json!({"cells": [all_call(), on_day_call(R1_DAY)], "overrides": overrides}),
            ] {
                let (r, header) = post(&m, &body).await;
                assert_eq!(
                    (r.status, said(&r.json)),
                    (400, format!("bad_request: {code}")),
                    "{what}: {body}: {}",
                    r.json
                );
                assert_eq!(header, None, "{what}");
            }
        }
    }
    // The varied cell of `solve` is a cell given a value.
    let solve = json!({"vary": r1(), "target": all_call(), "equals": "50", "lo": "0", "hi": "100"});
    for overrides in [json!([listed(open_list(), &[], &[r1()])]), json!([members(day_list(R1_DAY), &[])])] {
        let (r, _) = post(&m, &json!({"cell": all_call(), "overrides": overrides, "solve": solve})).await;
        assert_eq!((r.status, said(&r.json)), (400, format!("bad_request: {MEMBER}")), "{overrides}: {}", r.json);
    }
}

/// The same value under two lists counts once and stands under each among the canonical overrides, and so for a value and a list. The
/// client's check of 5.9 passes. Two value overrides of one cell are refused, whatever they say.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_value_twice_counts_once_and_stands_as_it_was_written() {
    let m = mesh("ev-same").await;
    let all = cell_json(&m, ALL, &[]);
    let cell = tak_cell(&m, R2_DAY, "r2");
    let twice = json!({"cell": all_call(), "asof": MESH_NOW, "overrides": [value(r2(), "40"), value(r2(), "40")]});
    let (r, _) = post(&m, &twice).await;
    assert_eq!((r.status, said(&r.json)), (400, "bad_request: E_CANON_ARG_DUPLICATE".into()), "{}", r.json);

    let row = [(r2(), "40")];
    let overrides = json!([listed(open_list(), &row, &[]), listed(day_list(R2_DAY), &row, &[])]);
    let (r, header) = post(&m, &json!({"cell": all_call(), "asof": MESH_NOW, "overrides": overrides})).await;
    assert_eq!((said(&r.json), header.as_deref()), ("140".into(), Some("1")), "{}", r.json);
    let mut canon =
        [slice_json(&m, TAK, &[], &["day", "id"]), slice_json(&m, TAK, &[("day", "date", R2_DAY)], &["id"])]
            .map(|s| (core_slice_id(&s), canonical_slice_override(&s, &[(cell.clone(), "40")], &[])));
    canon.sort_by(|a, b| a.0.cmp(&b.0));
    check_scenario(&r, &all, Some(MESH_NOW), &json!(canon.map(|c| c.1)), None);

    let overrides = json!([value(r2(), "40"), listed(open_list(), &row, &[])]);
    says(&m, &overrides, &[(all_call(), "140"), (on_day_call(R2_DAY), "40")], &[r2()], "a value and a list").await;
}

// ---- the cells that are new -------------------------------------------------------------------------------------------------------------

/// In the order written, each once, a recorded and a removed one not named; exactly ten and the full number when there are more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_new_cells_are_named_in_the_order_written_and_at_most_ten() {
    let m = mesh("ev-new").await;
    let id = |k: usize| tak("2025-06-01", &format!("n{k:02}"));
    let overrides = json!([
        value(id(7), "1"),
        listed(open_list(), &[(id(9), "1"), (id(2), "1")], &[r1()]),
        value(id(9), "1"),
        value(id(1), "1"),
    ]);
    let named = [id(7), id(9), id(2), id(1)];
    says(&m, &overrides, &[(all_call(), "4"), (r1(), "not_covered: no code")], &named, "four").await;
    // Of a figure that reads none of them as well: they are the change's, not the figure's.
    says(&m, &overrides, &[(format!(r#"{FEE}(id: "a")"#), "5")], &named, "a figure beside them").await;
    for n in [10, 11, 12] {
        let cells: Vec<String> = (1..=n).rev().map(id).collect();
        let overrides: Value = cells.iter().map(|c| value(c.clone(), "1")).collect();
        says(&m, &overrides, &[(all_call(), &(100 + n).to_string())], &cells, &format!("{n} cells")).await;
    }
}

/// Whether a cell is recorded is told to nobody who may not read its function: it is neither named nor counted, by the item, its
/// total and the header. The reader who may read it is told all of it, whichever of the two asks first. The cells of `takings` are
/// given as objects (4.4): written as a call, one is refused to him who may not read it, and the whole request with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_is_told_nothing_of_the_cells_of_a_function_he_may_not_read() {
    let m = serve_lite("ev-readers", &lines(), None, |c| {
        c.rate.enabled = false;
        let policy = format!(r#"{{"{TAK}":{{"principals":["alice"]}}}}"#);
        c.policy = datumesh_http::config::Policy::from_json(policy.as_bytes()).unwrap();
        c.api_keys.insert_hash(
            &datumesh_core::sha256_hex(ALICE.as_bytes()),
            datumesh_http::apikeys::Principal { id: "alice".into(), per_minute: None },
        );
    })
    .await;
    let fee = |id: &str| format!(r#"{FEE}(id: "{id}")"#);
    let hidden = |id: &str| json!({"cell": tak_cell(&m, "2025-06-01", id), "value": num("1")});
    let names_of = |ids: &[String]| ids.iter().map(|id| tak("2025-06-01", id)).collect::<Vec<_>>();
    let ids: Vec<String> = (1..=11).map(|k| format!("n{k:02}")).collect();
    let recorded = json!({"cell": tak_cell(&m, R1_DAY, "r1"), "value": num("1")});

    // Eleven of the hidden function and then one of an open one; one hidden alone; a hidden one that is recorded.
    let mut many: Vec<Value> = ids.iter().map(|id| hidden(id)).collect();
    many.push(value(fee("c"), "1"));
    let cases = [
        ("eleven and an open one", Value::Array(many), [names_of(&ids), vec![fee("c")]].concat(), vec![fee("c")]),
        ("a hidden one alone", json!([hidden("n01")]), names_of(&ids[..1]), vec![]),
        ("a hidden one that is recorded", json!([recorded]), vec![], vec![]),
    ];
    for (what, overrides, all, open) in &cases {
        for (who, token, new) in
            [("alice", Some(ALICE), all), ("a stranger", None, open), ("alice again", Some(ALICE), all)]
        {
            let what = format!("{what}: {who}");
            let body = json!({"cells": [fee("a"), fee("b")], "asof": MESH_NOW, "overrides": overrides});
            let (r, header) = post_as(&m, &body, token).await;
            assert_eq!((r.status, header), (200, None), "{what}: {}", r.json);
            let items = r.json.as_array().unwrap();
            assert_eq!([said(&items[0]["envelope"]), said(&items[1]["envelope"])], ["5", "7"], "{what}: {}", r.json);
            for item in items {
                names(item, new, &what);
            }
            let body = json!({"cell": fee("a"), "asof": MESH_NOW, "overrides": overrides});
            let (r, header) = post_as(&m, &body, token).await;
            assert_eq!(said(&r.json), "5", "{what}: {}", r.json);
            assert_eq!(header, (!new.is_empty()).then(|| new.len().to_string()), "{what}: the header");
        }
    }
}

/// The varied cell comes last. The answer is found by halves: the first middle is it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_varied_cell_of_solve_joins_its_lists_and_is_new() {
    let m = mesh("ev-solve").await;
    let solve = json!({"vary": r2(), "target": on_day_call(R2_DAY), "equals": "40", "lo": "0", "hi": "80"});
    let other = tak("2025-06-01", "x");
    for (overrides, value_of_all, count) in [(json!([]), "140", "1"), (json!([value(other, "3")]), "143", "2")] {
        let body = json!({"cell": all_call(), "asof": MESH_NOW, "overrides": overrides, "solve": solve});
        let (r, header) = post(&m, &body).await;
        assert_eq!(said(&r.json), value_of_all, "{}", r.json);
        assert_eq!(r.json["scenario"]["solved"]["value"]["value"], "40", "{}", r.json);
        assert_eq!(header.as_deref(), Some(count), "{overrides}");
        assert!(!String::from_utf8_lossy(&r.body).contains("not_recorded"), "{}", r.json);
    }
}

// ---- the mesh document -----------------------------------------------------------------------------------------------------------------------

/// A mesh says which rule it follows, beside `host` and not among the endpoints, and core reads it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_mesh_document_says_the_rule() {
    let m = mesh("ev-doc").await;
    let doc = m.raw("/.well-known/datumesh-mesh.json").await.1;
    let v: Value = serde_json::from_slice(&doc).unwrap();
    assert_eq!(v["whatif_rule"], "as_if_recorded", "{v}");
    assert_eq!(v["host"], HOST);
    assert_eq!(v["endpoints"]["whatif"], format!("https://{HOST}/whatif"), "the endpoint is what it was: {v}");
    let keys = m.raw("/.well-known/datumesh.json").await.1;
    let read = |doc: &[u8]| {
        datumesh_core::resolve_mesh(
            HOST,
            datumesh_core::Retrieval::Response { status: 200, body: Some(&keys) },
            datumesh_core::Retrieval::Response { status: 200, body: Some(doc) },
        )
        .unwrap()
        .mesh
        .whatif_as_if_recorded
    };
    assert!(read(&doc));
    // The core of the released 0.7.1 passes over a member it does not know.
    let released = datumesh_core_071::resolve_mesh(
        HOST,
        datumesh_core_071::Retrieval::Response { status: 200, body: Some(&keys) },
        datumesh_core_071::Retrieval::Response { status: 200, body: Some(&doc) },
    );
    assert_eq!(released.unwrap().mesh.endpoints["whatif"], format!("https://{HOST}/whatif"));
    // A mesh that says nothing, or something else, follows the older rule and is a mesh all the same.
    for other in [None, Some(json!("one_list")), Some(json!(true))] {
        let mut old = v.clone();
        match &other {
            None => drop(old.as_object_mut().unwrap().remove("whatif_rule")),
            Some(x) => old["whatif_rule"] = x.clone(),
        }
        assert!(!read(&serde_json::to_vec(&old).unwrap()), "{other:?}");
    }
}
