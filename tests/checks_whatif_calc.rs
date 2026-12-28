//! The checks beside a scenario and beside a calculation by its text (SPEC 16.10, 5.9; provisional; BRIEF-checks.md): the member
//! `"checks": true` of `/whatif`, of one cell and of many, and of `/x/calc`. Written from the specification before the source, NOT
//! compiled or run here. The world is `common/checks_world.rs`.
//!
//! 1. a scenario that mends a day, one that breaks one, one that gives the check itself, the statement, the explanation, the figure
//!    that is checked: the checks are worked out with the overrides in place, stand beside `scenario` and not in it, and core reads
//!    them; a value found by `solve` is in place too; nothing of it is kept;
//! 2. several cells of one request: each has its own; one that stops has none, and is the item it would be without the question;
//! 3. without the member the bytes are those of a request that does not have it; with another value than `true` it is `E_SCHEMA`;
//! 4. a calculation has the checks of what it reads, none of its own; a cell that failed and was caught is on its way; one that has no
//!    value has none.
//!
//! Open in the text and chosen here: where a calculation's answer has the member; it is taken at the top or under `calculation`, as
//! `calc.rs` takes the others.

#[path = "common/calculus.rs"]
mod calculus;
#[path = "common/checks_world.rs"]
mod checks_world;
mod common;
#[path = "common/crworld.rs"]
mod crworld;

use calculus::{cell_json, core_id, scenario_value, Reply};
use checks_world as w;
use checks_world::{asking, at, said, says, D1, D2, D3, D4};
use common::readpath::*;
use serde_json::{json, Value};

fn balance(account: &str) -> String {
    format!(r#"{}(account: "{account}")"#, at("ledger/balance"))
}

fn year(account: &str) -> String {
    format!(r#"{}(account: "{account}")"#, at("year"))
}

fn row(day: &str, n: &str, v: &str) -> Value {
    json!({"cell": format!(r#"{}(account: "1200", day: {day}, n: {n})"#, at("ledger/row")), "value": {"type": "number", "value": v}})
}

/// A value given to a cell of the account 1200 and a day.
fn given(f: &str, day: &str, ty: &str, v: &str) -> Value {
    json!({"cell": w::day_call(w::PFX, f, "1200", day), "value": {"type": ty, "value": v}})
}

fn days(which: &[&str]) -> Vec<String> {
    which.iter().map(|d| w::day_call(w::PFX, "ledger/bank_agrees", "1200", d)).collect()
}

async fn calc(m: &Served, body: &Value) -> Reply {
    m.post_raw("/x/calc", serde_json::to_vec(body).unwrap()).await
}

/// The member `m` of a calculation's answer, at the top or under `calculation`.
fn of_calc<'a>(r: &'a Reply, m: &str) -> Option<&'a Value> {
    r.json.get("calculation").and_then(|a| a.get(m)).or_else(|| r.json.get(m))
}

// ---- 1. a scenario --------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scenario_has_the_checks_with_its_changes_in_place() {
    let m = w::world("cw-one").await;
    let cases: Vec<(&str, Vec<Value>, &str, Value)> = vec![
        ("the third day is mended", vec![row(D3, "1", "1250")], "1607", said([2, 1, 0, 1], &[])),
        ("the first day is broken", vec![row(D1, "1", "61")], "1558", said([0, 1, 2, 1], &days(&[D1, D3]))),
        (
            "the difference changes, and its explanation fits no more",
            vec![row(D2, "1", "270")],
            "1577",
            said([1, 0, 2, 1], &days(&[D2, D3])),
        ),
        (
            "the statement is given",
            vec![given("ledger/bank", D3, "number", "1200"), given("ledger/bank", D4, "number", "7")],
            "1557",
            said([3, 1, 0, 0], &[]),
        ),
        (
            "another amount was explained",
            vec![given("ledger/noted", D2, "number", "40")],
            "1557",
            said([1, 0, 2, 1], &days(&[D2, D3])),
        ),
        (
            "the check is given",
            vec![given("ledger/bank_agrees", D3, "string", "agreed")],
            "1557",
            said([2, 1, 0, 1], &[]),
        ),
        (
            "a word that is none",
            vec![given("ledger/bank_agrees", D3, "string", "fine")],
            "1557",
            said([1, 1, 0, 2], &[]),
        ),
        (
            "the movement that is checked is given",
            vec![given("ledger/movement", D3, "number", "1250")],
            "1607",
            said([2, 1, 0, 1], &[]),
        ),
    ];
    let cell = cell_json(&m, &at("ledger/balance"), &[("account", "string", "1200")]);
    for (what, overrides, value, want) in &cases {
        let body = json!({"cell": balance("1200"), "asof": MESH_NOW, "overrides": overrides, "checks": true});
        let r = m.whatif(&body).await;
        assert_eq!((r.status, scenario_value(&r).as_str()), (200, *value), "{what}: {}", w::text(&r));
        assert_eq!(&r.json["checks"], want, "{what}: {}", w::text(&r));
        assert!(r.json["scenario"].get("checks").is_none(), "{what}: beside the scenario, not in it");
        let canonical =
            datumesh_core::json::parse(&serde_json::to_vec(&r.json["scenario"]["overrides"]).unwrap()).unwrap();
        let req = datumesh_core::Request::new(&core_id(&cell), Some(MESH_NOW))
            .unwrap()
            .with_whatif(&canonical, None)
            .unwrap()
            .with_checks();
        let a = datumesh_core::check_answer(r.status, &r.body, &datumesh_core::Keys::new(), &req)
            .unwrap_or_else(|e| panic!("{what}: check_answer: {e}: {}", w::text(&r)));
        assert_eq!(a.checks.expect("core reads the member").not_agreed, want["not_agreed"].as_u64().unwrap(), "{what}");
        // Without the member: the same scenario, and the bytes of a request that never had it.
        let plain = m.whatif(&json!({"cell": balance("1200"), "asof": MESH_NOW, "overrides": overrides})).await;
        assert_eq!(w::without(&r.json), plain.json, "{what}");
        assert!(plain.json.get("checks").is_none(), "{what}");
        // Nothing is kept of it, neither of the figure nor of a check.
        let path = asking(&w::cell("ledger/balance", "account=1200"));
        says(&m, &path, "1557", &w::of_1200(), "a scenario is never a fact").await;
    }
}

/// The value that `solve` finds is in place when the checks are worked out: the row for which the third day is the bank's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_value_found_by_solve_is_in_place() {
    let m = w::world("cw-solve").await;
    let day = w::day_call(w::PFX, "ledger/movement", "1200", D3);
    let solve = json!({"vary": format!(r#"{}(account: "1200", day: {D3}, n: 1)"#, at("ledger/row")),
        "target": day, "equals": "1250", "lo": "1249", "hi": "1251"});
    let r = m.whatif(&json!({"cell": day, "overrides": [], "solve": solve, "checks": true})).await;
    assert_eq!((r.status, scenario_value(&r).as_str()), (200, "1250"), "{}", w::text(&r));
    assert_eq!(r.json["checks"], said([1, 0, 0, 0], &[]), "{}", w::text(&r));
}

/// A scenario of a corrected class: the correction that is taken back breaks the day, and the parent's cell says its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scenario_over_a_class_that_corrects() {
    let m = w::world("cw-sub").await;
    let day = w::day_call(w::PFX, "tax_ledger/movement", "1200", D3);
    let mended = json!([row(D3, "1", "1200")]);
    let r = m.whatif(&json!({"cell": day, "overrides": mended, "checks": true})).await;
    assert_eq!((scenario_value(&r).as_str(), &r.json["checks"]), ("1250", &said([1, 0, 0, 0], &[])), "{}", w::text(&r));
    let broken = json!([given("tax_ledger/correction", D3, "number", "49")]);
    let r = m.whatif(&json!({"cell": day, "overrides": broken, "checks": true})).await;
    let own = w::day_call(w::PFX, "tax_ledger/bank_agrees", "1200", D3);
    assert_eq!(r.json["checks"], said([0, 0, 1, 0], &[own]), "the class's own check: {}", w::text(&r));
}

// ---- 2. several cells --------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn several_cells_of_one_request_each_have_their_own() {
    let m = w::world("cw-many").await;
    let gated = format!(r#"{}(account: "1200")"#, at("gated"));
    let turnover = format!(r#"{}(account: "1200")"#, at("ledger/turnover"));
    let cells = [balance("1200"), balance("1000"), year("1200"), gated, turnover, format!("{}(", at("year"))];
    let overrides = json!([row(D3, "1", "1250")]);
    let r = m.whatif(&json!({"cells": cells, "asof": MESH_NOW, "overrides": overrides, "checks": true})).await;
    assert_eq!(r.status, 200, "{}", w::text(&r));
    let want = [
        Some(said([2, 1, 0, 1], &[])),
        Some(said([4, 0, 0, 0], &[])),
        Some(said([3, 1, 0, 1], &[])),
        None,
        Some(said([0; 4], &[])),
        None,
    ];
    let plain = m.whatif(&json!({"cells": cells, "asof": MESH_NOW, "overrides": overrides})).await;
    for (i, want) in want.iter().enumerate() {
        let item = &r.json[i];
        assert_eq!(item["envelope"].get("checks"), want.as_ref(), "item {i}: {item}");
        assert_eq!(item["request"], json!(cells[i]));
        let alone =
            m.whatif(&json!({"cell": cells[i], "asof": MESH_NOW, "overrides": overrides, "checks": true})).await;
        assert_eq!((&item["envelope"], &item["status"]), (&alone.json, &json!(alone.status)), "item {i}: as alone");
        assert_eq!(w::without(&item["envelope"]), plain.json[i]["envelope"], "item {i}: the plain one and the checks");
    }
    assert_eq!(r.json[3]["envelope"]["stop"]["text"], w::TOO_HIGH, "{}", r.json[3]);
    assert!(!w::text(&plain).contains("\"checks\""), "{}", w::text(&plain));
}

// ---- 3. the member ------------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_member_has_the_value_true_or_is_not_there() {
    let m = w::world("cw-member").await;
    let overrides = json!([row(D3, "1", "1250")]);
    let bad = [json!(false), json!("true"), json!(1), json!(null), json!([]), json!({}), json!("1")];
    for value in &bad {
        for body in [
            json!({"cell": balance("1200"), "overrides": overrides, "checks": value}),
            json!({"cells": [balance("1200")], "overrides": overrides, "checks": value}),
        ] {
            let r = m.whatif(&body).await;
            assert_eq!((r.status, r.json["outcome"].as_str()), (400, Some("bad_request")), "{body}: {}", w::text(&r));
            assert_eq!(r.json["error"], "E_SCHEMA", "{body}: {}", w::text(&r));
        }
        let body = json!({"formula": balance("1200"), "checks": value});
        let r = calc(&m, &body).await;
        assert_eq!((r.status, r.json["error"].as_str()), (400, Some("E_SCHEMA")), "{body}: {}", w::text(&r));
    }
    // The question of the address has no place in a what-if: the cell there is no request for a figure.
    let body = json!({"cell": format!("{}?dm_checks=1", balance("1200")), "overrides": overrides});
    let r = m.whatif(&body).await;
    assert!(r.status == 400 && r.json.get("scenario").is_none(), "{}", w::text(&r));
    // An override's argument named `checks` asks for nothing.
    let named = format!(r#"{}(checks: "1200")"#, at("named"));
    let r = m.whatif(&json!({"cell": named, "overrides": overrides})).await;
    assert_eq!((scenario_value(&r).as_str(), r.json.get("checks")), ("1607", None), "{}", w::text(&r));
}

// ---- 4. a calculation -----------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_calculation_has_the_checks_of_what_it_reads() {
    let m = w::world("cw-calc").await;
    let movement = |day: &str| w::day_call(w::PFX, "ledger/movement", "1200", day);
    let day_list = format!(r#"sum({}(account: "1200", day: *))"#, at("ledger/movement"));
    let bank4 = w::day_call(w::PFX, "ledger/bank", "1200", D4);
    let cases = [
        (format!("{} * 2", balance("1200")), "3114", w::of_1200()),
        (format!("{} + {}", balance("1200"), balance("1000")), "1587", said([5, 1, 1, 1], &days(&[D3]))),
        // The same day by two ways counts once.
        (format!("{} + {}", balance("1200"), movement(D3)), "2757", w::of_1200()),
        (day_list, "1557", w::of_1200()),
        (
            format!("if {} > 0 then {} else {}", movement(D1), movement(D2), movement(D3)),
            "250",
            said([1, 1, 0, 0], &[]),
        ),
        // A cell that failed and was caught is on the way: the fourth day, whose statement is not there.
        (format!("otherwise({bank4} + {}, 0)", movement(D4)), "0", said([0; 4], &[])),
        (format!("otherwise({} / {bank4}, 0)", movement(D4)), "0", said([0, 0, 0, 1], &[])),
        (format!(r#"{}(account: "1200") * 1"#, at("ledger/turnover")), "1557", said([0; 4], &[])),
        ("1 + 1".to_string(), "2", said([0; 4], &[])),
    ];
    for (formula, value, want) in &cases {
        // The plain one first: a check that reads a figure keeps its receipt, as any question does, and a lineage names what is kept.
        let plain = calc(&m, &json!({ "formula": formula })).await;
        let asked = calc(&m, &json!({"formula": formula, "checks": true})).await;
        assert_eq!(asked.status, 200, "{formula}: {}", w::text(&asked));
        assert_eq!(of_calc(&asked, "value"), Some(&json!(value)), "{formula}: {}", w::text(&asked));
        assert_eq!(of_calc(&asked, "checks"), Some(want), "{formula}: {}", w::text(&asked));
        assert_eq!(of_calc(&plain, "checks"), None, "{formula}: {}", w::text(&plain));
        let mut rest = asked.json.clone();
        rest.as_object_mut().unwrap().remove("checks");
        if let Some(a) = rest.get_mut("calculation") {
            a.as_object_mut().unwrap().remove("checks");
        }
        assert_eq!(rest, plain.json, "{formula}: the plain one and the checks");
    }
}

/// A calculation as of before the statements says what held then; one that stops, or has no value, says nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_calculation_as_of_an_instant_and_one_without_a_value() {
    let m = w::world("cw-calc-asof").await;
    w::feed(&m, &[w::bank(w::PFX, "1200", D3, "1200")], "2026-11-15T12:00:02.000000Z");
    let formula = format!("{} * 1", balance("1200"));
    for (asof, want) in [
        (Some("2026-11-15T12:00:01.000000Z"), w::of_1200()),
        (None, said([2, 1, 0, 1], &[])),
        (Some(w::PASSED), said([2, 1, 0, 1], &[])),
    ] {
        let mut body = json!({"formula": formula, "checks": true});
        if let Some(a) = asof {
            body["asof"] = json!(a);
        }
        let r = calc(&m, &body).await;
        assert_eq!(of_calc(&r, "checks"), Some(&want), "{asof:?}: {}", w::text(&r));
    }
    let gated = format!(r#"{}(account: "1200") * 1"#, at("gated"));
    for formula in [gated, format!("{} / 0", balance("1200")), w::day_call(w::PFX, "ledger/bank", "1200", D4)] {
        let r = calc(&m, &json!({"formula": formula, "checks": true})).await;
        assert_ne!(r.status, 200, "{formula}: {}", w::text(&r));
        assert!(!w::text(&r).contains("\"checks\""), "{formula}: {}", w::text(&r));
        assert_eq!(r.json, calc(&m, &json!({ "formula": formula })).await.json, "{formula}: as without the question");
    }
}
