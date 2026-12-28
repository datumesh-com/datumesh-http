//! The rows whose value is this, `where(read, value)`, and licences (SPEC 8.5, 15.13 "Only the licences of the rows listed count";
//! provisional; BRIEF-where.md, CONTRACT-where-engine.md cases 19 and 20). Written from the specification before the source, NOT
//! compiled or run here. The world is `common/where_world.rs`; the figures are declared for no licence, so a figure that lists a
//! cell under the restricted one is refused (403 `unlicensed`), in every way of asking.
//!
//! 1. a restricted row that comes to a day and leaves it: the day's figure is given, refused, given, and refused again; a day it is
//!    not on is given all the while, though `filter`, which rests on every row, is refused for each day;
//! 2. a restricted AMOUNT counts by the date of its row;
//! 3. a row recorded again with the SAME date under another licence: the value is equal, the figure is refused all the same;
//! 4. two rows that change places, one of them restricted, the sums equal;
//! 5. where the restricted licence is declared for the figure, it is given under that licence while the row is there, and under an open
//!    one when the row has left;
//! 6. a calculation by text over rows whose function the reader may not read (the mesh's policy) is refused, as it is for the
//!    whole list, and given to the reader who may.

#[path = "common/calculus.rs"]
mod calculus;
mod common;
#[path = "common/where_world.rs"]
mod where_world;

use common::lite::{Lite, HOST, K_FROM, NOW};
use common::pub031::{run, write};
use common::readpath::*;
use datumesh_http::keydoc::with_declaration;
use datumesh_store::Store;
use where_world as w;
use where_world::{D1, D2, D3, DAYS};

/// A refused figure: 403 `unlicensed`, no receipt.
const REFUSED: &str = "refused";

fn short(said: &str) -> String {
    if said.starts_with("403 unlicensed") {
        REFUSED.to_string()
    } else {
        said.to_string()
    }
}

/// The three days of figure `f` by the cell, twice, by the batch and by the page, against `want`.
async fn says(m: &Served, f: &str, want: [&str; 3], what: &str) {
    for turn in ["first", "again"] {
        for (day, want) in DAYS.iter().zip(want) {
            let r = m.get_any(&w::cell_path(f, day)).await;
            assert_eq!(short(&w::said(r.status, &r.json)), want, "{what}: {f} of {day}, {turn}: {}", w::text(&r));
            if want == REFUSED {
                assert!(r.json.get("receipt").is_none(), "{what}: a refusal shows no receipt: {}", w::text(&r));
            }
        }
    }
    let batch: Vec<String> = w::ask_batch(m, f).await.iter().map(|s| short(s)).collect();
    assert_eq!(batch, want, "{what}: the batch of {f}");
    let (page, left_out) = w::ask_page(m, f).await;
    let whole: Vec<Option<String>> = want.iter().map(|v| (*v != REFUSED).then(|| v.to_string())).collect();
    assert_eq!(page, whole, "{what}: the page of {f}");
    assert_eq!(left_out, want.iter().filter(|v| **v == REFUSED).count() as u64, "{what}: the page of {f} says so");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restricted_row_that_comes_and_goes() {
    let m = w::world("wl-comes").await;
    says(&m, "total", ["15", "7", "0"], "no restricted row").await;
    // c is on the second day, restricted: the other days have nothing to do with it.
    w::feed(&m, 0, &[w::date_restricted("c", D2)]);
    says(&m, "total", ["15", REFUSED, "0"], "c is restricted, on the second day").await;
    says(&m, "above", ["16", REFUSED, "1"], "the figure above").await;
    says(&m, "n", ["2", REFUSED, "0"], "how many").await;
    says(&m, "total_all", [REFUSED; 3], "the control rests on every row").await;
    // It comes to the first day.
    w::feed(&m, 1, &[w::date_restricted("c", D1)]);
    says(&m, "above", [REFUSED, "1", "1"], "c came to the first day").await;
    says(&m, "total", [REFUSED, "0", "0"], "c came to the first day").await;
    says(&m, "n", [REFUSED, "0", "0"], "c came to the first day").await;
    // It leaves for the third: the refusal is not kept.
    w::feed(&m, 2, &[w::date_restricted("c", D3)]);
    says(&m, "total", ["15", "0", REFUSED], "c left the first day").await;
    says(&m, "above", ["16", "1", REFUSED], "c left the first day").await;
    // And back: nor is the permission.
    w::feed(&m, 3, &[w::date_restricted("c", D1)]);
    says(&m, "total", [REFUSED, "0", "0"], "c is back").await;
    says(&m, "above", [REFUSED, "1", "1"], "c is back").await;
    // Withdrawn: the withdrawal counts for time, and not for the licence.
    w::feed(&m, 4, &[w::date_withdrawn("c")]);
    says(&m, "total", ["15", "0", "0"], "c is withdrawn").await;
    // As of then, each instant has its own answer.
    for (k, want) in [(1, ["15", REFUSED, "0"]), (2, [REFUSED, "0", "0"]), (3, ["15", "0", REFUSED])] {
        for (day, want) in DAYS.iter().zip(want) {
            let got = short(&w::ask_asof(&m, "total", day, w::BEFORE[k]).await);
            assert_eq!(got, want, "as of before feed {k}: {day}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restricted_amount_counts_by_the_date_of_its_row() {
    let m = w::world("wl-amount").await;
    says(&m, "total", ["15", "7", "0"], "before").await;
    w::feed(&m, 0, &[w::amount_restricted("c", "7")]);
    says(&m, "total", ["15", REFUSED, "0"], "the amount of c is restricted").await;
    says(&m, "n", ["2", "1", "0"], "its date is open").await;
    // The date moves, in the open; the amount goes with it.
    w::feed(&m, 1, &[w::date("c", D1)]);
    says(&m, "total", [REFUSED, "0", "0"], "c came to the first day").await;
    w::feed(&m, 2, &[w::date("c", D3)]);
    says(&m, "total", ["15", "0", REFUSED], "c left for the third").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_date_under_another_licence_changes_the_answer_though_the_value_is_equal() {
    let m = w::world("wl-same").await;
    says(&m, "above", ["16", "8", "1"], "before").await;
    w::feed(&m, 0, &[w::date_restricted("a", D1)]);
    says(&m, "above", [REFUSED, "8", "1"], "a has the same date, restricted").await;
    says(&m, "total", [REFUSED, "7", "0"], "a has the same date, restricted").await;
    w::feed(&m, 1, &[w::date("a", D1)]);
    says(&m, "above", ["16", "8", "1"], "and open again").await;
    // The same with an amount, which the figure reads at the key of a listed row.
    w::feed(&m, 2, &[w::amount_restricted("a", "10")]);
    says(&m, "above", [REFUSED, "8", "1"], "the amount of a, equal and restricted").await;
    w::feed(&m, 3, &[w::amount("a", "10")]);
    says(&m, "above", ["16", "8", "1"], "and open again").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restricted_row_that_changes_places_with_an_open_one() {
    let m = w::world("wl-places").await;
    // a, b and c have 5 each, so that no sum moves; c is restricted on the second day.
    w::feed(&m, 0, &[w::amount("a", "5"), w::amount("c", "5"), w::date_restricted("c", D2)]);
    says(&m, "above", ["11", REFUSED, "1"], "c on the second day").await;
    w::feed(&m, 1, &[w::date("a", D2), w::date_restricted("c", D1)]);
    says(&m, "above", [REFUSED, "6", "1"], "a and c changed places").await;
    says(&m, "n", [REFUSED, "1", "0"], "a and c changed places").await;
    w::feed(&m, 2, &[w::date("a", D1), w::date_restricted("c", D2)]);
    says(&m, "above", ["11", REFUSED, "1"], "and back").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_declared_figure_carries_the_licence_only_while_the_row_is_there() {
    let lite = Lite::new("wl-declared");
    let f = write(&lite, "fixture.jsonl", &w::world_lines());
    run(&lite, &f, NOW).unwrap_or_else(|e| panic!("fixture refused: {e}"));
    let doc = lite.store.namespace(HOST).unwrap().unwrap().keydoc;
    let (doc, _) = with_declaration(HOST, &doc, &w::at("total"), w::RESTRICTED, K_FROM, None).unwrap();
    lite.store.put_namespace(HOST, &doc, NOW).unwrap();
    let m = build_served(lite, None, |_| {}).await;
    let moves = [None, Some(D2), Some(D1), Some(D3), Some(D1)];
    for (k, to) in moves.iter().enumerate() {
        if let Some(to) = to {
            w::feed(&m, k - 1, &[w::date_restricted("c", to)]);
        }
        let on = to.unwrap_or("");
        for (i, day) in DAYS.iter().enumerate() {
            let v = m.get(&w::cell_path("total", day)).await;
            let c_is_here = *day == on || (to.is_none() && i == 1);
            let own = if i == 0 { 15 } else { 0 };
            assert_eq!(v["receipt"]["value"], (own + if c_is_here { 7 } else { 0 }).to_string(), "step {k}: {day}");
            let restricted = v["receipt"]["licence"] == w::RESTRICTED;
            assert_eq!(restricted, *day == on, "step {k}: {day}: {}", v["receipt"]["licence"]);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_calculation_over_rows_the_reader_may_not_read_is_refused() {
    let policy = format!(r#"{{"{}":{{"principals":["alice"]}}}}"#, w::at("amount"));
    let m = serve_lite("wl-policy", &w::world_lines(), None, |cfg| {
        cfg.policy = datumesh_http::config::Policy::from_json(policy.as_bytes()).unwrap();
        cfg.api_keys.insert_hash(
            &datumesh_core::sha256_hex(common::ALICE.as_bytes()),
            datumesh_http::apikeys::Principal { id: "alice".into(), per_minute: None },
        );
    })
    .await;
    let (amounts, dates) = (format!("{}(id: *)", w::at("amount")), format!("{}(id: *)", w::at("date")));
    // By value over the function itself, at the keys of open rows, and the control over the whole list.
    let closed = [
        (format!("count(where({amounts}, 10))"), "1"),
        (format!("sum(for_each({amounts}, where({dates}, {D1})))"), "15"),
        (format!("sum({amounts})"), "22"),
        // A value that no row has: the refusal does not say so.
        (format!("count(where({amounts}, 11))"), "0"),
    ];
    for (formula, want) in &closed {
        let r = w::calc(&m, formula).await;
        assert_eq!((r.status, r.json["outcome"].as_str()), (403, Some("unlicensed")), "{formula}: {}", w::text(&r));
        let body = serde_json::to_vec(&serde_json::json!({ "formula": formula })).unwrap();
        let r = m
            .http
            .post(format!("{}/x/calc", m.base))
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {}", common::ALICE))
            .body(body)
            .send()
            .await
            .unwrap();
        let status = r.status().as_u16();
        let v: serde_json::Value = serde_json::from_slice(&r.bytes().await.unwrap()).unwrap();
        let a = v.get("calculation").unwrap_or(&v);
        assert_eq!((status, a["value"].as_str()), (200, Some(*want)), "{formula}, asked by alice: {v}");
    }
    let open = w::calc(&m, &format!("count(where({dates}, {D1}))")).await;
    assert_eq!(w::calc_value(&open), "2", "the dates are for everyone");
}
