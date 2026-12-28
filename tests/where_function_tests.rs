//! The test run of a function that uses `where(read, value)` (SPEC 7.2, 15.13; provisional; BRIEF-where.md). Written from the
//! specification before the source, NOT compiled or run here. The test run reads the rows itself, not through the engine, so it can be
//! wrong where the mesh is right: a wrong `expect` must fail, a right one pass, and the rows a test gives must be the rows seen.
//!
//! Assumed: the case `empty(<function>)` of the public rule, for a `where` that finds no row and for the amounts read at no key, is
//! the test of a day that no row has.

#[path = "common/calculus.rs"]
mod calculus;
mod common;
#[path = "common/where_world.rs"]
mod where_world;

use calculus::*;
use serde_json::{json, Value};
use where_world as w;
use where_world::{D1, D2, D3};

/// The data (8 lines), the function (the 9th), then its tests from the 10th.
const FN_LINE: usize = 9;

fn day(d: &str) -> Value {
    json!({"type": "date", "value": d})
}

fn lines(tests: Vec<String>) -> Vec<String> {
    let mut v = w::recorded_functions();
    v.extend(w::three_rows());
    v.push(formula_line(
        &w::at("total"),
        &w::total_of(&w::list()),
        &w::day_sig(r#"{"type":"number","unit":"1"}"#),
        None,
    ));
    v.extend(tests);
    v
}

fn test_of(d: &str, inputs: Option<Value>, expect: &str) -> String {
    test_line(&w::at("total"), &w::call("total", d), inputs, None, num(expect))
}

/// The tests the public rule asks for: both ends of the extent, a day with no row.
fn the_three() -> Vec<String> {
    vec![test_of(D1, None, "15"), test_of(D2, None, "7"), test_of(D3, None, "0")]
}

fn with(more: Vec<String>) -> Vec<String> {
    let mut t = the_three();
    t.extend(more);
    lines(t)
}

#[test]
fn the_tests_of_a_function_over_the_rows_of_a_day_run_and_pass() {
    let (lite, r) = checked("wt-pass", &lines(the_three()));
    r.unwrap_or_else(|e| panic!("{e}"));
    assert!(lite.bound_tx(&w::at("total")).is_some());
}

#[test]
fn a_wrong_expectation_fails_at_its_line() {
    // What the whole list would give, and what no row would.
    for (label, wrong) in [("wt-whole", "22"), ("wt-none", "0")] {
        refused(label, &with(vec![test_of(D1, None, wrong)]), FN_LINE + 4, "E_TESTS_FAILING", &[]);
    }
}

#[test]
fn a_date_that_a_test_gives_moves_the_row() {
    let given = |id: &str, d: &str| Some(json!({ (w::row("date", id)): day(d) }));
    let more = vec![
        test_of(D1, given("a", D2), "5"),
        test_of(D2, given("a", D2), "17"),
        test_of(D3, given("a", D3), "10"),
        test_of(D1, Some(json!({ (w::row("amount", "a")): num("100") })), "105"),
        test_of(D1, Some(json!({ (w::row("amount", "c")): num("100") })), "15"),
        test_of(D1, Some(json!({ (w::row("date", "a")): {"withdrawn": "Recorded in error."} })), "5"),
    ];
    let (_, r) = checked("wt-given", &with(more));
    r.unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_row_that_a_test_adds_or_removes_is_seen() {
    let list = |f: &str| format!("{}(id: *)", w::at(f));
    let more = vec![
        test_of(D1, Some(json!({ (list("date")): {"remove": [w::row("date", "a")]} })), "5"),
        test_of(
            D1,
            Some(json!({
                (list("date")): {"add": { (w::row("date", "z")): day(D1) }},
                (list("amount")): {"add": { (w::row("amount", "z")): num("100") }},
            })),
            "115",
        ),
        // A row added on another day is no row of this one.
        test_of(D1, Some(json!({ (list("date")): {"add": { (w::row("date", "z")): day(D2) }} })), "15"),
    ];
    let (_, r) = checked("wt-added", &with(more));
    r.unwrap_or_else(|e| panic!("{e}"));
}

/// An added row that has no amount: no value, never a smaller sum.
#[test]
fn an_added_row_without_an_amount_is_absent() {
    let inputs = json!({ (format!("{}(id: *)", w::at("date"))): {"add": { (w::row("date", "z")): day(D1) }} });
    let t = test_line(&w::at("total"), &w::call("total", D1), Some(inputs), None, fault("E_FORMULA_ABSENT"));
    let (_, r) = checked("wt-absent", &with(vec![t]));
    r.unwrap_or_else(|e| panic!("{e}"));
}
