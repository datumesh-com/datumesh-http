//! Tests of a function that stops, at publish (SPEC 7.2 "Testing a stop"; provisional; BRIEF-stop.md). Written from the
//! specification before the source, NOT compiled or run here. A public mesh refuses a computed function whose tests leave a
//! derived case or a branch arm unexercised; the world is the rule's own (`common/calculus.rs`), with `gate(site)` of
//! `common/stop_world.rs`: `if reading(site) < 20 then 0 else stop(...)`, N = 10 (the then arm), S = 30 (the stop), ZZ has no
//! reading (the derived case `absent(reading)`).
//!
//! 1. `{"fault": "E_FORMULA_STOP"}` accepts any text, and with `text` the right one is accepted;
//! 2. with a wrong text the test fails: `E_TESTS_FAILING` at the line of the test; so does a test of the stop that expects
//!    another fault;
//! 3. the arm that ends in a stop is exercised only by a test that expects the stop and gets it: without one the file is
//!    refused with `E_TESTS_MISSING` at the line of the function, naming the unexercised branch.

#[path = "common/calculus.rs"]
mod calculus;
mod common;
#[path = "common/stop_world.rs"]
mod stop_world;

use calculus::*;
use common::pub031::function_line;
use serde_json::{json, Value};
use stop_world as sw;

/// The data (3 lines), the function (the 4th), then its tests from the 5th.
const FN_LINE: usize = 4;

fn lines(tests: Vec<String>) -> Vec<String> {
    let reading = sw::at("reading");
    let mut v = vec![
        function_line(&reading, &reading_sig(), None),
        site_cell(&reading, "N", "10"),
        site_cell(&reading, "S", "30"),
        formula_line(&sw::at("gate"), &sw::gate_source(), &reading_sig(), None),
    ];
    v.extend(tests);
    v
}

fn test_of(site: &str, expect: Value) -> String {
    test_line(&sw::at("gate"), &sw::call_of("gate", site), None, None, expect)
}

fn the_other_two() -> Vec<String> {
    vec![test_of("N", num("0")), test_of("ZZ", fault("E_FORMULA_ABSENT"))]
}

fn with_stop_test(expect: Value) -> Vec<String> {
    let mut t = the_other_two();
    t.push(test_of("S", expect));
    lines(t)
}

/// 1a. A test that expects the stop without a text accepts any text.
#[test]
fn a_test_that_expects_the_stop_without_a_text_accepts_any_text() {
    let (lite, r) = checked("sst-any", &with_stop_test(json!({"fault": "E_FORMULA_STOP"})));
    r.unwrap_or_else(|e| panic!("{e}"));
    assert!(lite.bound_tx(&sw::at("gate")).is_some());
}

/// 1b. With the right text it is accepted too.
#[test]
fn a_test_that_expects_the_stop_with_the_right_text_is_accepted() {
    let (_, r) = checked("sst-text", &with_stop_test(json!({"fault": "E_FORMULA_STOP", "text": sw::TEXT_HIGH})));
    r.unwrap_or_else(|e| panic!("{e}"));
}

/// 2a. With another text the test fails, at its own line, and nothing is written.
#[test]
fn a_test_that_expects_another_text_fails() {
    let wrong = json!({"fault": "E_FORMULA_STOP", "text": "The reading is fine"});
    refused("sst-wrong", &with_stop_test(wrong), FN_LINE + 3, "E_TESTS_FAILING", &[]);
}

/// 2b. A test that reaches the stop and expects another fault fails.
#[test]
fn a_test_that_expects_another_fault_of_a_stop_fails() {
    refused("sst-other", &with_stop_test(fault("E_FORMULA_DIV_ZERO")), FN_LINE + 3, "E_TESTS_FAILING", &[]);
}

/// 3. Without a test that expects the stop the arm of the stop is not exercised: refused at the function's line, naming it.
#[test]
fn the_arm_that_ends_in_a_stop_counts_only_through_a_test_that_expects_the_stop() {
    refused("sst-missing", &lines(the_other_two()), FN_LINE, "E_TESTS_MISSING", &["unexercised branches"]);
}
