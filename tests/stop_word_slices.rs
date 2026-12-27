//! The word `stop(text)` and lists (SPEC 5.6 `left_out.stops`, 15.12 "A formula that stops", 15.13; provisional; BRIEF-stop.md).
//! Written from the specification before the source, NOT compiled or run here. The world is `common/stop_world.rs`: `chk(line)`
//! over the ids L0..L5 gives 1 for L1 and L5, stops with TEXT_ONE for L2 and L4, stops with TEXT_TWO for L3, and has no value for
//! L0.
//!
//! 1. a page of the computed slice leaves out four cells, and says so: `left_out` is `{count: 4, reasons: {E_FORMULA_STOP: 3,
//!    not_covered: 1}, stops: {TEXT_ONE: 2, TEXT_TWO: 1}}`, the texts adding up to the reason;
//! 2. the same in CSV (the header `x-datumesh-left-out-stops`) and in Arrow (the schema metadata `left_out_stops`);
//! 3. a formula over the list is the first stop in key order, though L0 before it has no value, and `otherwise` does not catch
//!    it; a list of a function that cannot stop is as it was (`otherwise` gives 7).
//!
//! Open in the contract and chosen here: the value of the header and of the metadata is the JSON object of `stops`, as the page
//! writes it (the specification names the header and the metadata only in BRIEF-stop.md, not the form of their value).

#[path = "common/calculus.rs"]
mod calculus;
mod common;
#[path = "common/stop_world.rs"]
mod stop_world;

use arrow_array::{Array, StringArray};
use serde_json::{json, Value};
use stop_world as sw;

fn slice_path(f: &str, format: Option<&str>) -> String {
    let more = format.map(|f| format!("&format={f}")).unwrap_or_default();
    format!("/slice/{}?line=*{more}", sw::at(f))
}

fn lines_of(v: &Value) -> Vec<String> {
    v["members"]
        .as_array()
        .unwrap_or_else(|| panic!("no members: {v}"))
        .iter()
        .map(|m| m["receipt"]["cell"]["args"]["line"]["value"].as_str().unwrap().to_string())
        .collect()
}

fn left_out_wanted() -> Value {
    json!({
        "count": 4,
        "reasons": {"E_FORMULA_STOP": 3, "not_covered": 1},
        "stops": {(sw::TEXT_ONE): 2, (sw::TEXT_TWO): 1},
    })
}

/// 1. The page says what it left out, and with which texts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_of_a_computed_slice_says_which_texts_its_stops_gave() {
    let m = sw::world("sws-json").await;
    let v = m.get(&slice_path("chk", None)).await;
    assert_eq!(v["outcome"], "ok", "{v}");
    assert_eq!(lines_of(&v), ["L1", "L5"], "the members are the cells with a value: {v}");
    assert_eq!(v["left_out"], left_out_wanted(), "{v}");
    // A page of a list that cannot stop has no `stops`, whatever else it leaves out.
    let p = m.get(&slice_path("plain_chk", None)).await;
    assert!(p["left_out"].get("stops").is_none(), "{p}");
    assert_eq!(p["left_out"]["reasons"], json!({"not_covered": 1}), "{p}");
}

/// 2. CSV and Arrow carry the texts beside the reasons.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn csv_and_arrow_carry_the_stops_beside_the_count() {
    let m = sw::world("sws-tables").await;
    let (s, h, b) = sw::raw(&m, &slice_path("chk", Some("csv"))).await;
    assert_eq!(s, 200, "{}", String::from_utf8_lossy(&b));
    assert_eq!(h.get("x-datumesh-left-out").and_then(|v| v.to_str().ok()), Some("4"), "{h:?}");
    let header = h.get("x-datumesh-left-out-stops").and_then(|v| v.to_str().ok()).unwrap_or_else(|| panic!("{h:?}"));
    let stops: Value = serde_json::from_str(header).unwrap_or_else(|e| panic!("{e}: {header}"));
    assert_eq!(stops, left_out_wanted()["stops"], "{header}");
    let (s, _, b) = sw::raw(&m, &slice_path("chk", Some("arrow"))).await;
    assert_eq!(s, 200);
    let reader = arrow_ipc::reader::StreamReader::try_new(std::io::Cursor::new(&b), None).unwrap();
    let schema = reader.schema();
    assert_eq!(schema.metadata().get("left_out").map(String::as_str), Some("4"));
    let text = schema.metadata().get("left_out_stops").unwrap_or_else(|| panic!("{:?}", schema.metadata()));
    let stops: Value = serde_json::from_str(text).unwrap_or_else(|e| panic!("{e}: {text}"));
    assert_eq!(stops, left_out_wanted()["stops"], "{text}");
    let mut lines = Vec::new();
    for batch in reader {
        let batch = batch.unwrap();
        let col = batch.column_by_name("line").unwrap().as_any().downcast_ref::<StringArray>().unwrap();
        lines.extend((0..col.len()).map(|k| col.value(k).to_string()));
    }
    assert_eq!(lines, ["L1", "L5"]);
    // A page that left out no stop sets neither.
    let (_, h, _) = sw::raw(&m, &slice_path("plain_chk", Some("csv"))).await;
    assert!(h.get("x-datumesh-left-out-stops").is_none(), "{h:?}");
}

/// 3a. Each of the cells that stop answers with its own text and its own call.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_member_that_stops_answers_with_its_own_text_and_cell() {
    let m = sw::world("sws-cells").await;
    for (line, text) in [("L2", sw::TEXT_ONE), ("L3", sw::TEXT_TWO), ("L4", sw::TEXT_ONE)] {
        let r = m.get_any(&format!("/cell/{}?line={line}", sw::at("chk"))).await;
        sw::assert_stop(&r, text, Some(&sw::chk_call(line)));
    }
    let v = m.get(&format!("/cell/{}?line=L1", sw::at("chk"))).await;
    assert_eq!(v["receipt"]["value"], "1", "{v}");
}

/// 3b. A formula over the list is the first stop in key order (L2), not the absence of L0 before it, and not the fallback.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_formula_over_the_list_stops_at_the_first_stop_in_key_order_and_nothing_catches_it() {
    let m = sw::world("sws-list").await;
    for f in ["total", "safe_total"] {
        let r = m.get_any(&format!("/cell/{}?scale=1", sw::at(f))).await;
        sw::assert_stop(&r, sw::TEXT_ONE, Some(&sw::chk_call("L2")));
        let cell = calculus::cell_json(&m, &sw::at(f), &[("scale", "number", "1")]);
        let a = sw::checked(&r, &cell, None);
        sw::assert_core_stop(&a, sw::TEXT_ONE, Some(&sw::chk_call("L2")));
    }
}

/// 3c. A list of a function that cannot stop is as before: its member without a value ends the read and `otherwise` gives 7.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_list_of_a_function_that_cannot_stop_is_as_before() {
    let m = sw::world("sws-plain").await;
    let v = m.get(&format!("/cell/{}?scale=1", sw::at("plain_total"))).await;
    assert_eq!(v["receipt"]["value"], "7", "{v}");
}
