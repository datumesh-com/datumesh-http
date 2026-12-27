//! The word `stop(text)` at the mesh (SPEC 5.5 `fault` and `stop`, 5.9, 15.12, 15.13; provisional; BRIEF-stop.md). Written from
//! the specification before the source, NOT compiled or run here.
//!
//! The world is `common/stop_world.rs`: `gate(site)` stops for S (30 is not under 20) and gives 0 for N (10), `figure` is the
//! figure above it, `safe` an `otherwise` around that. What the tests fix, one sentence each:
//!
//! 1. a cell that reads a cell that stopped answers 404 `not_covered` with the fault, and `stop`: the text and, as a canonical
//!    call in the form of `resolved.call`, the cell BELOW (the one whose own formula stopped); core's `check_answer` reads it;
//! 2. the branch that is not chosen does not stop, and the cell that does names itself;
//! 3. `otherwise` around a figure that stops gives the stop;
//! 4. the status and the caching are an ordinary fault's;
//! 5. a batch item carries the same envelope as the cell alone;
//! 6. a scenario that makes a check fail stops, one that makes it good gives its value, an override of the cell that would stop
//!    replaces it, and several what-ifs in one question each have their own answer where one stops;
//! 7. `/x/calc`: a stop in the text of the calculation has the text alone, a stop below it has the cell too;
//! 8. a reader who may not receive the cell below gets the text without it, the one who may gets both;
//! 9. after a correction the figure is back; after the break again a kept receipt is given neither as current nor as `stale`,
//!    and an `asof` before the break still answers.
//!
//! Open in the contract and chosen here: the status of a stop in `/x/calc` is 404 as the other faults of `/x/calc` are
//! (`calc.rs` there asserts only a 4xx); a reader without the right to read the `gate` function is an `unlicensed` reader by the
//! mesh's policy (`principals`), the check the mesh already makes for an answer.

#[path = "common/calculus.rs"]
mod calculus;
mod common;
#[path = "common/stop_world.rs"]
mod stop_world;

use calculus::*;
use common::readpath::*;
use serde_json::{json, Value};
use stop_world as sw;

fn a_cell(m: &Served, f: &str, site: &str) -> Value {
    sw::cell_of(m, f, "site", site)
}

async fn calc_of(m: &Served, formula: &str) -> Reply {
    m.post_raw("/x/calc", serde_json::to_vec(&json!({ "formula": formula })).unwrap()).await
}

// ---- the answer of a cell ---------------------------------------------------------------------------------------------

/// 1. The envelope exactly: 404, `not_covered`, the fault, `stop` with the text and the cell below, as core reads it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_figure_above_a_check_that_stops_is_not_covered_with_the_text_and_the_cell_below() {
    let m = sw::world("sw-cell").await;
    let r = m.get_any(&sw::cell_path("figure", "S")).await;
    sw::assert_stop(&r, sw::TEXT_HIGH, Some(&sw::gate_call("S")));
    let a = sw::checked(&r, &a_cell(&m, "figure", "S"), None);
    sw::assert_core_stop(&a, sw::TEXT_HIGH, Some(&sw::gate_call("S")));
}

/// 2. The branch that is not chosen does not stop; the cell whose own formula stops names itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_branch_not_chosen_does_not_stop_and_the_cell_that_stops_names_itself() {
    let m = sw::world("sw-branch").await;
    for (f, want) in [("gate", "0"), ("figure", "10"), ("safe", "10")] {
        let v = m.get(&sw::cell_path(f, "N")).await;
        assert_eq!(v["receipt"]["value"], want, "{f}: {v}");
    }
    let r = m.get_any(&sw::cell_path("gate", "S")).await;
    sw::assert_stop(&r, sw::TEXT_HIGH, Some(&sw::gate_call("S")));
    let a = sw::checked(&r, &a_cell(&m, "gate", "S"), None);
    sw::assert_core_stop(&a, sw::TEXT_HIGH, Some(&sw::gate_call("S")));
}

/// 3. Nothing catches it: an `otherwise` around the figure gives the stop, not the fallback 7.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_otherwise_around_a_figure_that_stops_does_not_catch_it() {
    let m = sw::world("sw-otherwise").await;
    let r = m.get_any(&sw::cell_path("safe", "S")).await;
    sw::assert_stop(&r, sw::TEXT_HIGH, Some(&sw::gate_call("S")));
}

/// 4. HTTP status and caching as for another fault.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_status_and_the_caching_are_those_of_another_fault() {
    let m = sw::world("sw-caching").await;
    let (s_stop, h_stop, _) = sw::raw(&m, &sw::cell_path("figure", "S")).await;
    let (s_div, h_div, body) = sw::raw(&m, &sw::cell_path("broken", "N")).await;
    let div: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(div["fault"], "E_FORMULA_DIV_ZERO", "the control fault: {div}");
    assert_eq!(s_stop, s_div, "the same status");
    for h in ["cache-control", "vary"] {
        assert_eq!(h_stop.get(h), h_div.get(h), "the header {h}: {h_stop:?} against {h_div:?}");
    }
}

// ---- a batch ----------------------------------------------------------------------------------------------------------

/// 5. An item of a batch is the answer of the cell alone, with its status.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_item_that_stops_has_the_envelope_of_the_cell_alone() {
    let m = sw::world("sw-batch").await;
    let uris = [format!("{}?site=N", sw::at("figure")), format!("{}?site=S", sw::at("figure"))];
    let r = m.post_raw("/cells", serde_json::to_vec(&json!(uris)).unwrap()).await;
    assert_eq!(r.status, 200, "{}", sw::body_text(&r));
    let items = r.json.as_array().expect("an array");
    assert_eq!(items.len(), 2);
    assert_eq!((items[0]["status"].as_u64(), items[0]["envelope"]["outcome"].as_str()), (Some(200), Some("ok")));
    assert_eq!(items[1]["status"].as_u64(), Some(404), "{}", items[1]);
    sw::assert_stop_envelope(&items[1]["envelope"], sw::TEXT_HIGH, Some(&sw::gate_call("S")));
    let alone = m.get_any(&sw::cell_path("figure", "S")).await;
    assert_eq!(items[1]["envelope"], alone.json, "the same envelope as the cell alone");
}

// ---- a scenario -------------------------------------------------------------------------------------------------------

/// 6a. Overrides that make the check fail: the scenario stops as the cell would, and nothing is kept of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scenario_that_makes_the_check_fail_stops() {
    let m = sw::world("sw-whatif-stops").await;
    let ov = canonical_overrides(&[(a_cell(&m, "reading", "N"), "30")]);
    let r = m.whatif(&json!({"cell": sw::call_of("figure", "N"), "asof": MESH_NOW, "overrides": ov})).await;
    sw::assert_stop(&r, sw::TEXT_HIGH, Some(&sw::gate_call("N")));
    let a = check_scenario(&r, &a_cell(&m, "figure", "N"), Some(MESH_NOW), &ov, None);
    sw::assert_core_stop(&a, sw::TEXT_HIGH, Some(&sw::gate_call("N")));
    let real = m.get(&sw::cell_path("figure", "N")).await;
    assert_eq!(real["receipt"]["value"], "10", "a scenario is never a fact: {real}");
}

/// 6b. Overrides that make the check good again give the scenario its value (30 would stop; 5 gives 5 + 0).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scenario_that_makes_the_check_good_gives_its_value() {
    let m = sw::world("sw-whatif-mends").await;
    let plain = m.get_any(&sw::cell_path("figure", "S")).await;
    sw::assert_stop(&plain, sw::TEXT_HIGH, Some(&sw::gate_call("S")));
    let ov = canonical_overrides(&[(a_cell(&m, "reading", "S"), "5")]);
    let r = m.whatif(&json!({"cell": sw::call_of("figure", "S"), "asof": MESH_NOW, "overrides": ov})).await;
    assert_eq!((r.status, scenario_value(&r).as_str()), (200, "5"), "{}", sw::body_text(&r));
}

/// 6c. An override that gives a value to the cell that would stop replaces it, as an override replaces any cell: 30 + 1.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_override_of_the_cell_that_would_stop_replaces_it() {
    let m = sw::world("sw-whatif-replaces").await;
    let ov = canonical_overrides(&[(a_cell(&m, "gate", "S"), "1")]);
    let r = m.whatif(&json!({"cell": sw::call_of("figure", "S"), "asof": MESH_NOW, "overrides": ov})).await;
    assert_eq!(scenario_value(&r), "31", "{}", sw::body_text(&r));
}

/// 6d. Several what-ifs under one change: the figure of N stops, the figure of S is mended, `safe` of N stops; each item is
/// what `/whatif` gives for its text alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn several_what_ifs_in_one_question_where_one_stops_each_have_their_own_answer() {
    let m = sw::world("sw-whatif-many").await;
    let ov = canonical_overrides(&[(a_cell(&m, "reading", "N"), "30"), (a_cell(&m, "reading", "S"), "5")]);
    let texts = [sw::call_of("figure", "N"), sw::call_of("figure", "S"), sw::call_of("safe", "N")];
    let r = m.whatif(&json!({"cells": texts, "asof": MESH_NOW, "overrides": ov})).await;
    assert_eq!(r.status, 200, "{}", sw::body_text(&r));
    let items = r.json.as_array().expect("an array");
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["status"].as_u64(), Some(404));
    sw::assert_stop_envelope(&items[0]["envelope"], sw::TEXT_HIGH, Some(&sw::gate_call("N")));
    assert_eq!(items[1]["status"].as_u64(), Some(200));
    assert_eq!(items[1]["envelope"]["scenario"]["value"], "5", "{}", items[1]);
    assert_eq!(items[2]["status"].as_u64(), Some(404));
    sw::assert_stop_envelope(&items[2]["envelope"], sw::TEXT_HIGH, Some(&sw::gate_call("N")));
    for (i, text) in texts.iter().enumerate() {
        let single = m.whatif(&json!({"cell": text, "asof": MESH_NOW, "overrides": ov})).await;
        assert_eq!(items[i]["status"], json!(single.status), "item {i}");
        assert_eq!(items[i]["envelope"], single.json, "item {i}: the same envelope");
        assert_eq!(items[i]["request"], json!(text));
    }
}

// ---- a calculation ----------------------------------------------------------------------------------------------------

/// 7a. A stop in the text of the calculation has no cell to name: the text alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_in_the_text_of_a_calculation_has_the_text_alone() {
    let m = sw::world("sw-calc-own").await;
    let f = format!(r#"if {}(site: "N") > 5 then stop("The calculation says no") else 1"#, sw::at("reading"));
    let r = calc_of(&m, &f).await;
    sw::assert_stop(&r, "The calculation says no", None);
    assert!(r.json.get("value").is_none() && r.json.get("kind").is_none(), "{}", sw::body_text(&r));
}

/// 7b. A stop below the calculation has the cell too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_below_a_calculation_has_the_cell() {
    let m = sw::world("sw-calc-below").await;
    let r = calc_of(&m, &format!("{} + 1", sw::call_of("figure", "S"))).await;
    sw::assert_stop(&r, sw::TEXT_HIGH, Some(&sw::gate_call("S")));
    let r = calc_of(&m, &format!("{} + 1", sw::call_of("figure", "N"))).await;
    let answer = r.json.get("calculation").unwrap_or(&r.json);
    assert_eq!(
        (r.status, answer["value"].as_str()),
        (200, Some("11")),
        "a good check does not stop: {}",
        sw::body_text(&r)
    );
}

// ---- who may receive the cell -----------------------------------------------------------------------------------------

/// 8. The cell below is the reader's to receive or not: without the right to read `gate` the text comes alone, with it both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_without_the_right_to_the_cell_below_gets_the_text_alone() {
    let policy = format!(r#"{{"{}":{{"principals":["alice"]}}}}"#, sw::at("gate"));
    let m = serve_lite("sw-licence", &sw::world_lines(), None, |cfg| {
        cfg.policy = datumesh_http::config::Policy::from_json(policy.as_bytes()).unwrap();
        cfg.api_keys.insert_hash(
            &datumesh_core::sha256_hex(common::ALICE.as_bytes()),
            datumesh_http::apikeys::Principal { id: "alice".into(), per_minute: None },
        );
    })
    .await;
    // The premises: the anonymous reader may not have `gate` and may have the figure above it.
    let gate = m.get_any(&sw::cell_path("gate", "S")).await;
    assert_eq!((gate.status, gate.json["outcome"].as_str()), (403, Some("unlicensed")), "{}", sw::body_text(&gate));
    let plain = m.get_any(&sw::cell_path("figure", "N")).await;
    assert_eq!(plain.status, 200, "{}", sw::body_text(&plain));
    // The anonymous reader: the text, and no cell.
    let anon = m.get_any(&sw::cell_path("figure", "S")).await;
    sw::assert_stop(&anon, sw::TEXT_HIGH, None);
    assert!(!sw::body_text(&anon).contains(&sw::gate_call("S")), "the cell is not told in any member");
    // Alice has it: the text and the cell.
    let url = format!("{}{}", m.base, sw::cell_path("figure", "S"));
    let r = m.http.get(url).header("authorization", format!("Bearer {}", common::ALICE)).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 404);
    let v: Value = serde_json::from_slice(&r.bytes().await.unwrap()).unwrap();
    sw::assert_stop_envelope(&v, sw::TEXT_HIGH, Some(&sw::gate_call("S")));
}

// ---- a figure that was good, a correction, a break --------------------------------------------------------------------

/// 9. The figure of N is 10 and is kept; the input moves to 30 (it stops: no kept receipt, as current or as stale); a correction
/// to 12 gives 12 again; a new break stops again, while an `asof` before each break still answers what was true then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_a_correction_the_figure_is_back_and_after_a_new_break_a_kept_receipt_is_not_given() {
    let m = sw::world("sw-kept").await;
    let reading = sw::at("reading");
    let fig = sw::cell_path("figure", "N");
    let v = m.get(&fig).await;
    assert_eq!(v["receipt"]["value"], "10", "{v}");
    let again = m.get(&fig).await;
    assert_eq!(again["receipt"], v["receipt"], "the figure is kept");

    sw::feed(&m, &[site_cell(&reading, "N", "30")], sw::T2);
    let r = m.get_any(&fig).await;
    sw::assert_stop(&r, sw::TEXT_HIGH, Some(&sw::gate_call("N")));
    let before = m.get(&format!("{fig}&asof={}", sw::BETWEEN_1_2)).await;
    assert_eq!(before["receipt"]["value"], "10", "as of before the break: {before}");

    sw::feed(&m, &[site_cell(&reading, "N", "12")], sw::T3);
    let v = m.get(&fig).await;
    assert_eq!(v["receipt"]["value"], "12", "after the correction the figure is back: {v}");

    sw::feed(&m, &[site_cell(&reading, "N", "31")], sw::T4);
    let r = m.get_any(&fig).await;
    sw::assert_stop(&r, sw::TEXT_HIGH, Some(&sw::gate_call("N")));
    assert_ne!(r.json["outcome"], "stale", "{}", sw::body_text(&r));
    let then = m.get(&format!("{fig}&asof={}", sw::BETWEEN_3_4)).await;
    assert_eq!(then["receipt"]["value"], "12", "as of before the second break: {then}");
    let first = m.get(&format!("{fig}&asof={}", sw::BETWEEN_1_2)).await;
    assert_eq!(first["receipt"]["value"], "10", "and before the first: {first}");
}
