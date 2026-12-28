//! The rows whose value is this, `where(read, value)`, at the mesh (SPEC 15.13, 8.2, 5.9; provisional; BRIEF-where.md). Written from the
//! specification before the source, NOT compiled or run here. The world is `common/where_world.rs`: rows with a date and an
//! amount, and figures by day.
//!
//! 1. a figure over `where` by every way of asking: the cell, a batch, a page of the figure over its days, a calculation by text;
//!    each beside the same figure by `filter`;
//! 2. a row that moves BETWEEN two questions: the day it left, the day it came to (which lists nothing that names it), a day that
//!    held no row at all, a move back, a withdrawal, a new row; with a figure of before each move still answered as of then;
//! 3. a scenario that moves a row, adds one, takes one out, and one that replaces the member set; several figures in one question;
//! 4. the receipt lists the rows of the day alone, and `/manifest` serves the list by value.
//!
//! The feeds write through a handle of their own on the store's file, as another process does: the mesh is told nothing.

#[path = "common/calculus.rs"]
mod calculus;
mod common;
#[path = "common/where_world.rs"]
mod where_world;

use calculus::*;
use common::readpath::*;
use serde_json::{json, Value};
use where_world as w;
use where_world::{D1, D2, D3, DAYS};

// ---- 1 and 2 ----------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_figure_by_every_way_of_asking_before_and_after_a_row_moves() {
    let m = w::world("wh-ways").await;
    w::every_way(&m, ["2", "1", "0"], ["15", "7", "0"], "three rows").await;
    // Asked twice: the second answers are held ones.
    w::every_way(&m, ["2", "1", "0"], ["15", "7", "0"], "three rows, asked again").await;
    w::feed(&m, 0, &[w::date("a", D2)]);
    w::every_way(&m, ["1", "2", "0"], ["5", "17", "0"], "a moved to the second day").await;
    // Into a day whose held figures list nothing at all.
    w::feed(&m, 1, &[w::date("b", D3)]);
    w::every_way(&m, ["0", "2", "1"], ["0", "17", "5"], "b moved to the empty day").await;
    w::feed(&m, 2, &[w::date("a", D1), w::amount("b", "6")]);
    w::every_way(&m, ["1", "1", "1"], ["10", "7", "6"], "a is back, and b has another amount").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_row_withdrawn_a_new_row_and_an_amount_that_comes_later() {
    let m = w::world("wh-new").await;
    w::every_way(&m, ["2", "1", "0"], ["15", "7", "0"], "three rows").await;
    w::feed(&m, 0, &[w::date_withdrawn("a")]);
    w::every_way(&m, ["1", "1", "0"], ["5", "7", "0"], "a is withdrawn").await;
    // A row with a date and no amount: no smaller sum, and the fallback of `safe`.
    w::feed(&m, 1, &[w::date("e", D1)]);
    assert_eq!(w::ask(&m, "n", D1).await, "2");
    for f in ["above", "total", "total_all"] {
        assert_eq!(w::ask(&m, f, D1).await, "404 not_covered E_FORMULA_ABSENT", "{f}");
    }
    assert_eq!(w::ask(&m, "safe", D1).await, "-1");
    assert_eq!(w::ask(&m, "total", D2).await, "7", "another day's figure is not touched");
    let (page, left_out) = w::ask_page(&m, "total").await;
    assert_eq!((page, left_out), (vec![None, Some("7".into()), Some("0".into())], 1), "the page says what it left out");
    // The amount comes: the figure that caught its absence must follow, though no receipt of it names that cell.
    w::feed(&m, 2, &[w::amount("e", "100")]);
    w::every_way(&m, ["2", "1", "0"], ["105", "7", "0"], "e has its amount").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_moves_with_no_question_between_and_two_rows_that_change_places() {
    let m = w::world("wh-two").await;
    w::every_way(&m, ["2", "1", "0"], ["15", "7", "0"], "three rows").await;
    // On the third day for a while, which nobody asked about then.
    w::feed(&m, 0, &[w::date("a", D3)]);
    w::feed(&m, 1, &[w::date("a", D2)]);
    w::every_way(&m, ["1", "2", "0"], ["5", "17", "0"], "a was on the third day and is on the second").await;
    // Both counts stay, the sums do not.
    w::feed(&m, 2, &[w::date("a", D1), w::date("b", D2)]);
    w::every_way(&m, ["1", "2", "0"], ["10", "12", "0"], "a and b changed places").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn as_of_before_each_move_the_figures_are_what_they_were() {
    let m = w::world("wh-asof").await;
    let was = [["15", "7", "0"], ["5", "17", "0"], ["0", "17", "5"], ["10", "7", "5"]];
    let moves = [w::date("a", D2), w::date("b", D3), w::date("a", D1)];
    for (k, line) in moves.iter().enumerate() {
        for (day, want) in DAYS.iter().zip(was[k]) {
            assert_eq!(w::ask(&m, "total", day).await, want, "before move {k}: {day}");
        }
        w::feed(&m, k, std::slice::from_ref(line));
        for (day, want) in DAYS.iter().zip(was[k + 1]) {
            assert_eq!(w::ask(&m, "total", day).await, want, "after move {k}: {day}");
        }
        // Every past, the oldest too, after each move, by `where` and by `filter`.
        for (j, then) in was.iter().enumerate().take(k + 1) {
            for (day, want) in DAYS.iter().zip(then) {
                for f in ["total", "total_all", "above"] {
                    let want =
                        if f == "above" { (want.parse::<i64>().unwrap() + 1).to_string() } else { want.to_string() };
                    assert_eq!(w::ask_asof(&m, f, day, w::BEFORE[j]).await, want, "{f} of {day} as of before move {j}");
                }
            }
        }
    }
}

// ---- 3. scenarios ------------------------------------------------------------------------------------------------------

fn day(d: &str) -> Value {
    json!({"type": "date", "value": d})
}

async fn scenario(m: &Served, f: &str, d: &str, overrides: &Value) -> String {
    let r = m.whatif(&json!({"cell": w::call(f, d), "asof": MESH_NOW, "overrides": overrides})).await;
    if r.status == 200 {
        scenario_value(&r)
    } else {
        w::said(r.status, &r.json)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scenario_reaches_the_rows_by_value() {
    let m = w::world("wh-whatif").await;
    // The real figures are held first.
    w::every_way(&m, ["2", "1", "0"], ["15", "7", "0"], "before").await;
    let list = format!("{}(id: *)", w::at("date"));
    let cases: [(&str, Value, [&str; 3]); 5] = [
        ("a date given", json!([{"cell": w::row("date", "a"), "value": day(D2)}]), ["5", "17", "0"]),
        (
            "a date and an amount given, into the empty day",
            json!([{"cell": w::row("date", "c"), "value": day(D3)}, {"cell": w::row("amount", "c"), "value": num("70")}]),
            ["15", "0", "70"],
        ),
        (
            "an amount of a row of another day",
            json!([{"cell": w::row("amount", "c"), "value": num("1000")}]),
            ["15", "1000", "0"],
        ),
        ("a row taken out", json!([{"slice": list, "add": [], "remove": [w::row("date", "b")]}]), ["10", "7", "0"]),
        (
            "the member set replaced",
            json!([{"slice": list, "members": [{"cell": w::row("date", "a"), "value": day(D3)}]}]),
            ["0", "0", "10"],
        ),
    ];
    for (what, overrides, want) in &cases {
        for (d, want) in DAYS.iter().zip(want) {
            for f in ["total", "total_all", "safe"] {
                assert_eq!(scenario(&m, f, d, overrides).await, *want, "{what}: {f} of {d}");
            }
        }
    }
    // A row added, with its amount beside it: `d` is no row of the store.
    let added = json!([
        {"slice": list, "add": [{"cell": w::row("date", "d"), "value": day(D1)}], "remove": []},
        {"slice": format!("{}(id: *)", w::at("amount")), "add": [{"cell": w::row("amount", "d"), "value": num("100")}], "remove": []},
    ]);
    assert_eq!(scenario(&m, "n", D1, &added).await, "3");
    assert_eq!(scenario(&m, "total", D1, &added).await, "115");
    // The same by two values alone: a row that is not recorded joins its lists (row 15 of 28 December 2026).
    let given = json!([
        {"cell": w::row("date", "d"), "value": day(D1)},
        {"cell": w::row("amount", "d"), "value": num("100")},
    ]);
    assert_eq!(scenario(&m, "n", D1, &given).await, "3");
    assert_eq!(scenario(&m, "total", D1, &given).await, "115");
    w::every_way(&m, ["2", "1", "0"], ["15", "7", "0"], "a scenario is never a fact").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn several_figures_under_one_change_are_each_what_the_single_question_gives() {
    let m = w::world("wh-whatif-many").await;
    let ov = json!([{"cell": w::row("date", "a"), "value": day(D2)}]);
    let texts = [w::call("n", D1), w::call("n", D2), w::call("above", D2), w::call("total_all", D2)];
    let r = m.whatif(&json!({"cells": texts, "asof": MESH_NOW, "overrides": ov})).await;
    assert_eq!(r.status, 200, "{}", w::text(&r));
    let items = r.json.as_array().expect("an array");
    let got: Vec<&str> = items.iter().map(|i| i["envelope"]["scenario"]["value"].as_str().unwrap_or("none")).collect();
    assert_eq!(got, ["1", "2", "18", "17"], "{}", w::text(&r));
}

// ---- 4. what the receipt lists --------------------------------------------------------------------------------------

/// The manifests of the receipt's entries, each as `/manifest` serves it.
async fn manifests(m: &Served, f: &str, d: &str) -> Vec<datumesh_core::Manifest> {
    let v = m.get(&w::cell_path(f, d)).await;
    let mut out = Vec::new();
    for e in v["receipt"]["inputs"].as_array().unwrap() {
        let e = e.as_str().unwrap();
        let parts: Vec<&str> = e.split(':').collect();
        assert_eq!((parts.len(), parts[0]), (3, "slice"), "{e}");
        let (status, body) = m.raw(&format!("/manifest/{}/{}", parts[1], parts[2])).await;
        assert_eq!(status, 200, "{e}: {}", String::from_utf8_lossy(&body));
        let man = datumesh_core::Manifest::from_json(&body).unwrap();
        assert_eq!(man.entry(), e, "the manifest is the entry's");
        out.push(man);
    }
    out
}

/// The dates of the members of a manifest, as `/receipt` serves them.
async fn values(m: &Served, man: &datumesh_core::Manifest) -> Vec<String> {
    let mut out = Vec::new();
    for h in man.members() {
        out.push(m.get(&format!("/receipt/{h}")).await["value"].as_str().unwrap().to_string());
    }
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_receipt_lists_the_rows_of_the_day_and_the_manifest_is_served() {
    let m = w::world("wh-manifest").await;
    for moved in [false, true] {
        if moved {
            w::feed(&m, 0, &[w::date("a", D2)]);
        }
        let rows: [&[&str]; 3] = if moved { [&["5"], &["10", "7"], &[]] } else { [&["10", "5"], &["7"], &[]] };
        for (d, amounts) in DAYS.iter().zip(rows) {
            let of_total = manifests(&m, "total", d).await;
            assert_eq!(of_total.len(), 2, "the rows and their amounts: {d}");
            let (by_value, at_keys): (Vec<_>, Vec<_>) = of_total.iter().partition(|x| x.slice().value_part().is_some());
            assert_eq!((by_value.len(), at_keys.len()), (1, 1), "{d}");
            let (cells, value) = by_value[0].slice().value_part().unwrap();
            assert_eq!(value.lexical(), *d, "the entry says of which value");
            assert_eq!(cells.function_name(), w::at("date"));
            assert_eq!(values(&m, by_value[0]).await, vec![d.to_string(); amounts.len()], "each member states the day");
            assert_eq!(values(&m, at_keys[0]).await, amounts.to_vec(), "the amounts of {d}, and no other");
        }
        // `filter` rests on every row, and says so.
        let all = manifests(&m, "total_all", D1).await;
        assert!(all.iter().all(|x| x.slice().value_part().is_none() && x.members().len() == 3));
    }
}
