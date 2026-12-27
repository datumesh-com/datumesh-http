//! A stop at the end of a chained call (SPEC 5.8, 16.6, 5.5 `stop`, 15.12; provisional; BRIEF-stop.md). Written from the
//! specification before the source, NOT compiled or run here.
//!
//! The class `unit` (key `id`): `next(id)` is recorded and returns a key of the class (u1 -> u2 -> u3), `gauge(id)` is worked out
//! `if flagc(id) = 0 then 1 else stop(...)`, with `flagc` 0 for u1 and u3 and 1 for u2. `unit(u1).next().gauge()` is `gauge` of
//! u2: the answer is the envelope of the last cell, with the stop and that cell as the cell below. The links that are read on
//! the way are not stops; a chain whose last cell is good gives its value.

mod common;
#[path = "common/crworld.rs"]
mod crworld;

use common::lite::*;
use common::pub031::{class_line, function_line, BEFORE};
use common::readpath::{build_served, Served};
use common::world::class_json;
use crworld::*;
use serde_json::json;

const UNIT: &str = "mesh-test.datumesh.com/scratch_stop/unit";
const FLAGC: &str = "mesh-test.datumesh.com/scratch_stop/flagc";
const TEXT: &str = "The unit is flagged: ask flagc";

fn id_sig(returns: &str) -> String {
    format!(r#"{{"args":{{"id":{STR}}},"order":["id"],"returns":{returns}}}"#)
}

/// The key encoding of a unit (16.5).
fn uk(id: &str) -> String {
    format!(r#"{UNIT}(id:"{id}")"#)
}

async fn world(label: &str) -> Served {
    let lite = Lite::new(label);
    let gauge = format!("{UNIT}/gauge");
    let next = format!("{UNIT}/next");
    let first = vec![
        function_line(FLAGC, &id_sig(NUM1), None),
        function_line(&next, &id_sig(&format!(r#"{{"classes":["{UNIT}"],"type":"string"}}"#)), None),
        formula_line(&gauge, &format!("if {FLAGC}(id: id) = 0 then 1 else stop(\"{TEXT}\")"), &id_sig(NUM1)),
        cell_line(FLAGC, &[("id", "string", "u1")], ("number", "0")),
        cell_line(FLAGC, &[("id", "string", "u2")], ("number", "1")),
        cell_line(FLAGC, &[("id", "string", "u3")], ("number", "0")),
    ];
    publish(&lite, "functions.jsonl", &first, BEFORE).unwrap_or_else(|e| panic!("functions: {e}"));
    let desc = class_json(
        &format!(r#"{{"id":{NONE_STR}}}"#),
        &["id"],
        &[("gauge", &fn_hash(&lite, &gauge)), ("next", &fn_hash(&lite, &next))],
        HOST,
        "",
    );
    let second = vec![
        class_line(UNIT, &desc, None),
        cell_line(&next, &[("id", "string", "u1")], ("string", &uk("u2"))),
        cell_line(&next, &[("id", "string", "u2")], ("string", &uk("u3"))),
    ];
    publish(&lite, "classes.jsonl", &second, NOW).unwrap_or_else(|e| panic!("classes: {e}"));
    build_served(lite, None, |_| {}).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chained_call_whose_last_cell_stops_answers_with_the_stop_and_that_cell() {
    let m = world("sws-chain").await;
    let a = ask(&m, &path(&format!("{UNIT}(u1).next().gauge()"), None)).await;
    assert_eq!((a.status, a.outcome(), a.fault()), (404, "not_covered", Some("E_FORMULA_STOP")), "{}", a.text);
    assert_eq!(a.v["stop"], json!({"text": TEXT, "cell": format!(r#"{UNIT}/gauge(id: "u2")"#)}), "{}", a.text);
    assert!(a.v.get("receipt").is_none(), "{}", a.text);
    // The method of the class, called on the key itself, says the same.
    let b = ask(&m, &path(&format!("{UNIT}(u2).gauge()"), None)).await;
    assert_eq!(b.v["stop"], a.v["stop"], "{}", b.text);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chained_call_whose_last_cell_is_good_gives_its_value() {
    let m = world("sws-chain-good").await;
    for call in [format!("{UNIT}(u2).next().gauge()"), format!("{UNIT}(u3).gauge()")] {
        let a = ask(&m, &path(&call, None)).await;
        assert_eq!((a.status, a.outcome(), a.value()), (200, "ok", Some("1")), "{call}: {}", a.text);
    }
}
