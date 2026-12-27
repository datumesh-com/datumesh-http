//! `POST /whatif`: which lists a what-if does not reach (tests first; the test writer's; branch what-if-many; provisional; NOT compiled
//! or run when written). Text: datumesh-spec-many SPEC.md 5.9 and the request of aeab6dbdaaf9e6ed7 of 25 Dec.
//!
//! World: `takings(day, id)` recorded, one cell of 100 on 2025-01-11 (r1); `all()` = sum(takings(day: *, id: *)); `between(from, to)` =
//! sum(takings(day: [from .. to], id: *)). What-if: add 40 on 2025-02-15 (r2) to the list takings(day: *, id: *): all() = 140,
//! between(2025-01-01, 2025-12-31) = 100, and the answer must say that r2 belongs to a list this figure reads and the what-if does not
//! change. The envelope of 5.9 stays byte for byte as it is.
//!
//! Provisional members (the request's; every name is its):
//! * `cells`: an item gets, beside `envelope`, `request` and `status`, a member `lists_missed`: an array of
//!   {"list": <slice object>, "not_added": [<cell object>...], "not_removed": [<cell object>...]}, sorted by the list's id; absent when
//!   there is nothing to say (the item is then byte for byte today's: exactly the three members).
//! * `cell`: the body is unchanged; the header `datumesh-lists-missed: <number of lists>`, absent when there is none.
//!
//! Cases: 1 both forms, both figures; 2 the other order of the cells; 3 a value override alone of an unrecorded cell (both figures told);
//! 4 a what-if that names every list read (all() and on_day(d); nothing told, no header), 4b only the open list named (on_day told), 4c a
//! list over a RANGE named is refused today (E_PARSE_URI); 5 a removed cell still in the other list (`not_removed`);
//! 6 the envelope of every item passes core's check (the single form's bytes; for the lists written as in 4.4); 7 a caller who may not
//! read the function of the list: what `whatif` answers him is printed, and the member tells nothing more.
//! NOT PINNED: how a slice object of a RANGE list or of a list of one day is written (4.4), so those lists are asserted only by
//! their function and `id: "*"`; the check of case 6 is done for the open list only.

#[path = "common/calculus.rs"]
mod calculus;
mod common;

use calculus::*;
use common::pub031::function_line;
use common::readpath::*;
use serde_json::{json, Value};

const TAK: &str = "mesh-test.datumesh.com/scratch_nr/takings";
const ALL: &str = "mesh-test.datumesh.com/scratch_nr/all";
const BETW: &str = "mesh-test.datumesh.com/scratch_nr/between";
const ON_DAY: &str = "mesh-test.datumesh.com/scratch_nr/on_day";
const R2_DAY: &str = "2025-02-15";

const TAK_SIG: &str = r#"{"args":{"day":{"type":"date","valid":true},"id":{"type":"string","valid":false}},"order":["day","id"],"returns":{"type":"number","unit":"1"}}"#;
const ALL_SIG: &str = r#"{"args":{},"order":[],"returns":{"type":"number","unit":"1"}}"#;
const BETW_SIG: &str = r#"{"args":{"from":{"type":"date","valid":false},"to":{"type":"date","valid":false}},"order":["from","to"],"returns":{"type":"number","unit":"1"}}"#;

const ON_DAY_SIG: &str =
    r#"{"args":{"d":{"type":"date","valid":false}},"order":["d"],"returns":{"type":"number","unit":"1"}}"#;

fn lines() -> Vec<String> {
    vec![
        function_line(TAK, TAK_SIG, None),
        cell_line(
            TAK,
            json!({"day": {"type": "date", "value": "2025-01-11"}, "id": {"type": "string", "value": "r1"}}),
            "100",
        ),
        formula_line(ALL, &format!("sum({TAK}(day: *, id: *))"), ALL_SIG, None),
        formula_line(BETW, &format!("sum({TAK}(day: [from .. to], id: *))"), BETW_SIG, None),
        formula_line(ON_DAY, &format!("sum({TAK}(day: d, id: *))"), ON_DAY_SIG, None),
    ]
}

fn all_call() -> String {
    format!("{ALL}()")
}

fn between_call() -> String {
    format!("{BETW}(from: 2025-01-01, to: 2025-12-31)")
}

fn r1_text() -> String {
    format!(r#"{TAK}(day: 2025-01-11, id: "r1")"#)
}

fn r2_text() -> String {
    format!(r#"{TAK}(day: {R2_DAY}, id: "r2")"#)
}

fn open_list() -> String {
    format!("{TAK}(day: *, id: *)")
}

fn range_list() -> String {
    format!("{TAK}(day: [2025-01-01 .. 2025-12-31], id: *)")
}

fn day_list() -> String {
    format!("{TAK}(day: {R2_DAY}, id: *)")
}

fn on_day_call() -> String {
    format!("{ON_DAY}(d: {R2_DAY})")
}

/// A slice override as a request writes it (calls as text).
fn so(list: &str, add: &[(String, &str)], remove: &[String]) -> Value {
    json!({"slice": list,
        "add": add.iter().map(|(c, v)| json!({"cell": c, "value": num(v)})).collect::<Vec<_>>(),
        "remove": remove})
}

async fn mesh(label: &str) -> Served {
    serve_lite(label, &lines(), None, |_| {}).await
}

/// `POST /whatif` with the response header `datumesh-lists-missed` as well.
async fn post(m: &Served, body: &Value) -> (u16, Option<String>, Vec<u8>) {
    let r = m
        .http
        .post(format!("{}/whatif", m.base))
        .header("content-type", "application/json")
        .body(serde_json::to_vec(body).unwrap())
        .send()
        .await
        .unwrap();
    let status = r.status().as_u16();
    let header = r.headers().get("datumesh-lists-missed").map(|h| h.to_str().unwrap().to_string());
    (status, header, r.bytes().await.unwrap().to_vec())
}

fn keys(v: &Value) -> Vec<String> {
    let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
    k.sort();
    k
}

const PLAIN: [&str; 3] = ["envelope", "request", "status"];
const TOLD: [&str; 4] = ["envelope", "lists_missed", "request", "status"];

async fn items(m: &Served, cells: &[String], ov: &Value) -> Vec<Value> {
    let r = m.whatif(&json!({"cells": cells, "asof": MESH_NOW, "overrides": ov})).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    r.json.as_array().unwrap_or_else(|| panic!("an array: {}", String::from_utf8_lossy(&r.body))).clone()
}

fn value_of(item: &Value) -> String {
    assert_eq!(item["envelope"]["outcome"], "scenario", "{item}");
    item["envelope"]["scenario"]["value"].as_str().unwrap().to_string()
}

/// What the item of `between` says: one list, of the function takings, open on `id`, not on `day`.
fn assert_told_between(m: &Served, item: &Value, added: &[Value], removed: &[Value]) {
    let nr = item["lists_missed"].as_array().unwrap_or_else(|| panic!("lists_missed: {item}"));
    assert_eq!(nr.len(), 1, "one list: {item}");
    let l = &nr[0];
    assert_eq!(keys(l), ["list", "not_added", "not_removed"], "{l}");
    assert_eq!(l["list"]["fn"], "takings", "{l}");
    assert_eq!(l["list"]["fn_hash"], json!(fn_hash(m, TAK)));
    assert_eq!(l["list"]["args"]["id"], "*", "the list is open on id: {l}");
    assert_ne!(l["list"]["args"]["day"], json!("*"), "the list reads a range of days, not all: {l}");
    assert_eq!(l["not_added"], json!(added), "{l}");
    assert_eq!(l["not_removed"], json!(removed), "{l}");
}

fn r_cell(m: &Served, id: &str, day: &str) -> Value {
    cell_json(m, TAK, &[("day", "date", day), ("id", "string", id)])
}

/// 1. Both forms, both figures. 0.8.x: all() = 140 (no member), between() = 100 and told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn both_forms_both_figures() {
    let m = mesh("nr-both").await;
    let ov = json!([so(&open_list(), &[(r2_text(), "40")], &[])]);
    let got = items(&m, &[all_call(), between_call()], &ov).await;
    assert_eq!(got.len(), 2);
    assert_eq!(keys(&got[0]), PLAIN, "all() reads the list the what-if changes: nothing to say, byte for byte today's");
    assert_eq!(value_of(&got[0]), "140");
    assert_eq!(keys(&got[1]), TOLD);
    assert_eq!(value_of(&got[1]), "100");
    assert_eq!(got[1]["request"], json!(between_call()));
    assert_told_between(&m, &got[1], &[r_cell(&m, "r2", R2_DAY)], &[]);
    // The single form: the body is unchanged (no member); the header counts the lists.
    let (s0, h0, b0) = post(&m, &json!({"cell": all_call(), "asof": MESH_NOW, "overrides": ov})).await;
    let (s1, h1, b1) = post(&m, &json!({"cell": between_call(), "asof": MESH_NOW, "overrides": ov})).await;
    assert_eq!((s0, h0), (200, None), "no list to tell: no header");
    assert_eq!((s1, h1), (200, Some("1".to_string())));
    let (j0, j1): (Value, Value) = (serde_json::from_slice(&b0).unwrap(), serde_json::from_slice(&b1).unwrap());
    assert_eq!(j0, got[0]["envelope"], "the body of `cell` is the envelope of the item");
    assert_eq!(j1, got[1]["envelope"]);
    assert!(j1.get("lists_missed").is_none(), "5.9's envelope has no such member: {j1}");
    // 6. The envelope passes core's check (the open list as 4.4 writes it).
    let slice = slice_json(&m, TAK, &[], &["day", "id"]);
    let canon = Value::Array(vec![canonical_slice_override(&slice, &[(r_cell(&m, "r2", R2_DAY), "40")], &[])]);
    for (call, body, cell) in [
        (all_call(), b0, cell_json(&m, ALL, &[])),
        (between_call(), b1, cell_json(&m, BETW, &[("from", "date", "2025-01-01"), ("to", "date", "2025-12-31")])),
    ] {
        let r = Reply { status: 200, json: serde_json::from_slice(&body).unwrap(), body };
        check_scenario(&r, &cell, Some(MESH_NOW), &canon, None);
        let _ = call;
    }
}

/// 2. The same list of cells in the other order: the same items, each at its place.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_other_order_of_the_cells() {
    let m = mesh("nr-order").await;
    let ov = json!([so(&open_list(), &[(r2_text(), "40")], &[])]);
    let first = items(&m, &[all_call(), between_call()], &ov).await;
    let got = items(&m, &[between_call(), all_call()], &ov).await;
    assert_eq!(keys(&got[0]), TOLD);
    assert_eq!(keys(&got[1]), PLAIN);
    assert_eq!(got[0], first[1], "an item does not depend on its place");
    assert_eq!(got[1], first[0]);
}

/// 3. A value override alone of an unrecorded cell: it changes no list, so both figures are told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_value_override_alone_of_an_unrecorded_cell_tells_both_figures() {
    let m = mesh("nr-value").await;
    let ov = json!([{"cell": r2_text(), "value": num("40")}]);
    let got = items(&m, &[all_call(), between_call()], &ov).await;
    assert_eq!((value_of(&got[0]), value_of(&got[1])), ("100".to_string(), "100".to_string()));
    assert_eq!(keys(&got[0]), TOLD, "{}", got[0]);
    assert_eq!(keys(&got[1]), TOLD);
    let r2 = r_cell(&m, "r2", R2_DAY);
    let nr = got[0]["lists_missed"].as_array().unwrap();
    assert_eq!(nr.len(), 1);
    assert_eq!(nr[0]["list"]["args"]["day"], "*", "all() reads the open list: {}", nr[0]);
    assert_eq!(nr[0]["not_added"], json!([r2]));
    assert_eq!(nr[0]["not_removed"], json!([]));
    assert_told_between(&m, &got[1], &[r2], &[]);
    let (_, h, _) = post(&m, &json!({"cell": all_call(), "asof": MESH_NOW, "overrides": ov})).await;
    assert_eq!(h, Some("1".to_string()));
}

/// 4. A what-if that names every list read: all() reads the open list, on_day(2025-02-15) the list of that day; both are named,
/// each adding r2 = 40. Nothing is told, and there is no header.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_what_if_that_names_every_list_read_tells_nothing() {
    let m = mesh("nr-every").await;
    let ov = json!([so(&open_list(), &[(r2_text(), "40")], &[]), so(&day_list(), &[(r2_text(), "40")], &[])]);
    let got = items(&m, &[all_call(), on_day_call()], &ov).await;
    assert_eq!((value_of(&got[0]), value_of(&got[1])), ("140".to_string(), "40".to_string()));
    for item in &got {
        assert_eq!(keys(item), PLAIN, "{item}");
    }
    for cell in [all_call(), on_day_call()] {
        let (s, h, b) = post(&m, &json!({"cell": cell, "asof": MESH_NOW, "overrides": ov})).await;
        assert_eq!((s, h), (200, None), "{}", String::from_utf8_lossy(&b));
        assert!(!String::from_utf8_lossy(&b).contains("lists_missed"));
    }
}

/// 4b. Only the first of the two: on_day(2025-02-15) is 0 and is told, with r2; all() is not told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn naming_only_the_open_list_tells_the_list_of_the_day() {
    let m = mesh("nr-day").await;
    let ov = json!([so(&open_list(), &[(r2_text(), "40")], &[])]);
    let got = items(&m, &[all_call(), on_day_call()], &ov).await;
    assert_eq!((value_of(&got[0]), value_of(&got[1])), ("140".to_string(), "0".to_string()));
    assert_eq!(keys(&got[0]), PLAIN);
    assert_eq!(keys(&got[1]), TOLD);
    let nr = got[1]["lists_missed"].as_array().unwrap();
    assert_eq!(nr.len(), 1, "{}", got[1]);
    assert_eq!(nr[0]["list"]["fn"], "takings");
    assert_eq!(nr[0]["list"]["args"]["id"], "*");
    assert_ne!(nr[0]["list"]["args"]["day"], json!("*"), "the list of one day: {}", nr[0]);
    assert_eq!(nr[0]["not_added"], json!([r_cell(&m, "r2", R2_DAY)]));
    assert_eq!(nr[0]["not_removed"], json!([]));
}

/// 4c. Naming a list over a RANGE is refused today (E_PARSE_URI): no member, no header. A small case of its own, so that it is noticed
/// when it becomes possible; another code is printed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn naming_a_range_list_is_refused_today() {
    let m = mesh("nr-range").await;
    let ov = json!([so(&range_list(), &[(r2_text(), "40")], &[])]);
    let r = m.whatif(&json!({"cells": [all_call(), between_call()], "asof": MESH_NOW, "overrides": ov})).await;
    let code = r.json["error"].as_str().or(r.json["fault"].as_str()).unwrap_or("none").to_string();
    eprintln!("a range list named: {} {} {code}", r.status, r.json["outcome"]);
    assert_eq!(r.json["outcome"], "bad_request", "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(code, "E_PARSE_URI", "(if it is another code, print and look: {})", String::from_utf8_lossy(&r.body));
    assert!(!String::from_utf8_lossy(&r.body).contains("lists_missed"));
    let (s, h, b) = post(&m, &json!({"cell": between_call(), "asof": MESH_NOW, "overrides": ov})).await;
    assert_eq!(s, 400, "{}", String::from_utf8_lossy(&b));
    assert_eq!(h, None, "no header on a refusal");
}

/// 5. A removed cell that is still in the other list: `not_removed`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_cell_still_in_the_other_list_is_told() {
    let m = mesh("nr-removed").await;
    let ov = json!([so(&open_list(), &[], &[r1_text()])]);
    let got = items(&m, &[all_call(), between_call()], &ov).await;
    assert_eq!(value_of(&got[0]), "0", "r1 is out of the open list");
    assert_eq!(value_of(&got[1]), "100", "and still in the list between() reads");
    assert_eq!(keys(&got[0]), PLAIN);
    assert_told_between(&m, &got[1], &[], &[r_cell(&m, "r1", "2025-01-11")]);
}

/// 7. A caller who may not read the function of the list. Today's answer to him is printed; the member must not tell him more: no
/// member on an item that is not a scenario, and no cell in it that the request did not name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_who_may_not_read_the_list_gets_no_more_through_the_member() {
    let policy = format!(r#"{{"{TAK}":{{"principals":["alice"]}}}}"#);
    let m = serve_lite("nr-policy", &lines(), None, |cfg| {
        cfg.policy = datumesh_http::config::Policy::from_json(policy.as_bytes()).unwrap();
    })
    .await;
    let ov = json!([so(&open_list(), &[(r2_text(), "40")], &[r1_text()])]);
    let r = m.whatif(&json!({"cells": [all_call(), between_call()], "asof": MESH_NOW, "overrides": ov})).await;
    eprintln!("whatif for a caller without the right to takings: {} {}", r.status, String::from_utf8_lossy(&r.body));
    let named: Vec<Value> = vec![r_cell(&m, "r1", "2025-01-11"), r_cell(&m, "r2", R2_DAY)];
    let Some(arr) = r.json.as_array() else {
        assert!(!String::from_utf8_lossy(&r.body).contains("lists_missed"), "refused whole: nothing told");
        return;
    };
    for item in arr {
        if item["envelope"]["outcome"] != "scenario" {
            assert!(item.get("lists_missed").is_none(), "an item that is no scenario tells no list: {item}");
        } else if let Some(nr) = item.get("lists_missed") {
            for l in nr.as_array().unwrap() {
                for c in l["not_added"].as_array().unwrap().iter().chain(l["not_removed"].as_array().unwrap()) {
                    assert!(named.contains(c), "a cell the caller did not name: {c}");
                }
            }
        }
    }
}
