//! The rows whose value is this, `where(read, value)`, and another mesh (SPEC 9.6, 15.13; provisional; BRIEF-where.md). Written from the
//! specification before the source, NOT compiled or run here. PostgreSQL, two meshes as `foreign_new_way.rs` makes them; the
//! lifetime of a current cell is one second.
//!
//! The lists of another mesh's recorded functions are not read today (`E_FOREIGN_UNAVAILABLE`, `foreign.rs`), and the contract leaves
//! open whether `where` reads them. So a figure here over the other mesh's ROWS must be either right or refused with that code, never
//! anything else: this mesh holds single cells of the other one, and a count over those is a wrong figure without a word.
//! [`right_or_refused`] prints which it was.
//!
//! What must be right in any case: rows recorded here beside single cells of the other mesh, whose figure is followed through
//! the list by value and through the read at its keys, neither of which has what the whole list has (the member-set row).

mod common;

use std::time::Duration;

use common::*;
use datumesh_core::json::Value;

const A: &str = "mesh-a.example";
const B: &str = "mesh-b.example";
const D1: &str = "2026-03-01";
const D2: &str = "2026-03-02";
const DATES: &str = r#"{"args":{"id":{"type":"string","valid":false}},"order":["id"],"returns":"date"}"#;
const AMOUNTS: &str =
    r#"{"args":{"id":{"type":"string","valid":false}},"order":["id"],"returns":{"type":"number","unit":"1"}}"#;
const BY_DAY: &str =
    r#"{"args":{"d":{"type":"date","valid":false}},"order":["d"],"returns":{"type":"number","unit":"1"}}"#;
const COUNT_BY_DAY: &str =
    r#"{"args":{"d":{"type":"date","valid":false}},"order":["d"],"returns":{"type":"number","unit":"count"}}"#;
const NO_ARGS_COUNT: &str = r#"{"args":{},"order":[],"returns":{"type":"number","unit":"count"}}"#;

/// The k-th instant at which something is recorded, on either mesh.
fn tx(k: u32) -> String {
    format!("2026-03-{:02}T09:00:00.000000Z", k + 1)
}

fn id(v: &str) -> datumesh_core::Args {
    args(&[("id", s(v))])
}

fn total(on_amount: &str, on_date: &str) -> String {
    format!("sum(for_each({on_amount}/amount(id: *), where({on_date}/date(id: *), d)))")
}

/// Both meshes have rows of their own, a (D1, 10), b (D1, 5) and c (D2, 7), and B has two single figures, `rate` and `today`.
async fn world() -> (Node, Node) {
    let b = Node::start(B, |_| {}).await;
    let b_base = b.base.clone();
    let a = Node::start(A, |c| {
        c.peers.insert(B.into(), b_base.clone());
        c.ttl.current = Duration::from_secs(1);
        c.ttl.binding = Duration::from_secs(1);
    })
    .await;
    for (node, h) in [(&a, A), (&b, B)] {
        node.stored(&format!("{h}/date"), DATES);
        node.stored(&format!("{h}/amount"), AMOUNTS);
        for (row, day, v) in [("a", D1, "10"), ("b", D1, "5"), ("c", D2, "7")] {
            node.put_value(&format!("{h}/date"), &id(row), d(day), &tx(1));
            node.put_value(&format!("{h}/amount"), &id(row), n(v), &tx(1));
        }
    }
    b.stored(&format!("{B}/rate"), AMOUNTS);
    b.put_value(&format!("{B}/rate"), &id("x"), n("2"), &tx(1));
    b.stored(&format!("{B}/today"), DATES);
    b.put_value(&format!("{B}/today"), &id("x"), d(D1), &tx(1));
    b.formula(&format!("{B}/total"), &total(B, B), BY_DAY);
    for f in ["date", "amount", "rate", "today", "total"] {
        let m = a.mesh.clone();
        let name = format!("{B}/{f}");
        tokio::task::spawn_blocking(move || m.foreign().ensure_name(&name).unwrap()).await.unwrap();
    }
    (a, b)
}

async fn after_the_lifetime() {
    tokio::time::sleep(Duration::from_millis(1300)).await;
}

async fn ask(a: &Node, f: &str, day: &str) -> Resp {
    a.get(&format!("/cell/{A}/{f}?d={day}")).await
}

fn value(r: &Resp) -> Option<String> {
    if r.outcome() != "ok" {
        return None;
    }
    r.json().get("receipt").and_then(|x| x.get("value")).and_then(Value::as_str).map(str::to_string)
}

async fn is(a: &Node, f: &str, day: &str, want: &str, what: &str) {
    let r = ask(a, f, day).await;
    assert_eq!(value(&r).as_deref(), Some(want), "{what}: {f} of {day}: {}", r.text());
}

/// The figure is `want`, or it is refused because the other mesh's rows are not read.
async fn right_or_refused(a: &Node, f: &str, day: &str, want: &str, what: &str) {
    let r = ask(a, f, day).await;
    match value(&r) {
        Some(v) => assert_eq!(v, want, "{what}: {f} of {day}: a wrong figure: {}", r.text()),
        None => {
            let json = r.json();
            let code = json.get("error").and_then(Value::as_str);
            assert_eq!(code, Some("E_FOREIGN_UNAVAILABLE"), "{what}: {f} of {day}: {}", r.text());
            assert!(json.get("receipt").is_none(), "{what}: {}", r.text());
        }
    }
    eprintln!(
        "where_foreign: {what}: {f} of {day}: {}",
        value(&r).map_or("refused".to_string(), |v| format!("{v}, right"))
    );
}

const OVER_THEIR_ROWS: [(&str, [&str; 2], [&str; 2]); 5] = [
    // (the figure here, D1 and D2 before a moves on B, and after)
    ("their_rows", ["15", "7"], ["5", "17"]),
    ("their_count", ["2", "1"], ["1", "2"]),
    ("their_total", ["15", "7"], ["5", "17"]),
    ("their_rows_all", ["15", "7"], ["5", "17"]),
    // This mesh's dates, the other's amounts: read at the keys of the rows.
    ("their_amounts", ["15", "7"], ["15", "7"]),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_figure_here_over_the_rows_of_another_mesh_is_right_or_refused_before_and_after_a_row_moves_there() {
    let (a, b) = world().await;
    a.formula(&format!("{A}/their_rows"), &total(B, B), BY_DAY);
    a.formula(&format!("{A}/their_count"), &format!("count(where({B}/date(id: *), d))"), COUNT_BY_DAY);
    a.formula(&format!("{A}/their_total"), &format!("{B}/total(d: d) * 1"), BY_DAY);
    let every = format!("sum(for_each({B}/amount(id: *), filter({B}/date(id: *), x -> x = d)))");
    a.formula(&format!("{A}/their_rows_all"), &every, BY_DAY);
    a.formula(&format!("{A}/their_amounts"), &total(B, A), BY_DAY);
    a.formula(&format!("{A}/one_day"), &format!("if {B}/date(id: id) = 2026-03-01 then 1 else 2"), AMOUNTS);
    a.formula(&format!("{A}/one_amount"), &format!("{B}/amount(id: id) * 1"), AMOUNTS);
    for (what, held) in [("nothing of the other mesh is held here", false), ("one row of it is held here", true)] {
        if held {
            // This mesh now has the date and the amount of a, and of no other row.
            for f in ["one_day", "one_amount"] {
                assert_eq!(a.get(&format!("/cell/{A}/{f}?id=a")).await.status, 200);
            }
        }
        for (f, before, _) in OVER_THEIR_ROWS {
            for (day, want) in [D1, D2].iter().zip(before) {
                right_or_refused(&a, f, day, want, what).await;
            }
        }
    }
    b.put_value(&format!("{B}/date"), &id("a"), d(D2), &tx(2));
    after_the_lifetime().await;
    for (what, held) in [("a moved there", false), ("a moved there, and its date is held here again", true)] {
        if held {
            let r = a.get(&format!("/cell/{A}/one_day?id=a")).await;
            assert_eq!(value(&r).as_deref(), Some("2"), "{}", r.text());
        }
        for (f, _, after) in OVER_THEIR_ROWS {
            for (day, want) in [D1, D2].iter().zip(after) {
                right_or_refused(&a, f, day, want, what).await;
            }
        }
    }
}

/// The value looked for is a cell of the other mesh: when it changes there, the rows here are those of the other day.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_value_looked_for_is_another_meshs_cell_and_is_followed() {
    let (a, b) = world().await;
    a.formula(
        &format!("{A}/on_their_day"),
        &format!(r#"count(where({A}/date(id: *), {B}/today(id: "x")))"#),
        NO_ARGS_COUNT,
    );
    let path = format!("/cell/{A}/on_their_day");
    let now = || async { value(&a.get(&path).await) };
    assert_eq!(now().await.as_deref(), Some("2"));
    b.put_value(&format!("{B}/today"), &id("x"), d(D2), &tx(2));
    after_the_lifetime().await;
    assert_eq!(now().await.as_deref(), Some("1"), "the day there is the second");
    a.put_value(&format!("{A}/date"), &id("a"), d(D2), &tx(3));
    assert_eq!(now().await.as_deref(), Some("2"), "and a row came to it here");
}

/// Rows recorded here, times a cell of the other mesh: a change on either side is seen, whichever comes first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rows_here_beside_a_cell_of_another_mesh_follow_both() {
    let (a, b) = world().await;
    a.formula(&format!("{A}/worth"), &format!(r#"{} * {B}/rate(id: "x")"#, total(A, A)), BY_DAY);
    is(&a, "worth", D1, "30", "before").await;
    is(&a, "worth", D2, "14", "before").await;
    // Here: a row moves.
    a.put_value(&format!("{A}/date"), &id("a"), d(D2), &tx(2));
    is(&a, "worth", D1, "10", "a moved here").await;
    is(&a, "worth", D2, "34", "a moved here").await;
    // There: the rate, and nothing here.
    b.put_value(&format!("{B}/rate"), &id("x"), n("3"), &tx(3));
    after_the_lifetime().await;
    is(&a, "worth", D1, "15", "the rate changed there").await;
    is(&a, "worth", D2, "51", "the rate changed there").await;
    // Both, with no question between: the rate there, a new row and an amount here.
    b.put_value(&format!("{B}/rate"), &id("x"), n("4"), &tx(4));
    a.put_value(&format!("{A}/amount"), &id("e"), n("100"), &tx(4));
    a.put_value(&format!("{A}/date"), &id("e"), d(D1), &tx(5));
    a.put_value(&format!("{A}/amount"), &id("c"), n("8"), &tx(5));
    after_the_lifetime().await;
    is(&a, "worth", D1, "420", "both changed").await;
    is(&a, "worth", D2, "72", "both changed").await;
}

/// `foreign_new_way.rs` case 1 through the list by value: the way goes from a cell here to a cell there with an EQUAL value, so the
/// old receipt is kept, which cites the rows as they were; then the cell there changes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_way_that_moved_because_a_row_left_follows_the_other_meshs_cell() {
    let (a, b) = world().await;
    a.stored(&format!("{A}/rate"), AMOUNTS);
    a.put_value(&format!("{A}/rate"), &id("x"), n("2"), &tx(1));
    let keyed = format!("if {} = 15 then {A}/rate(id: \"x\") else {B}/rate(id: \"x\")", total(A, A));
    a.formula(&format!("{A}/way"), &keyed, BY_DAY);
    let counted = format!("if count(where({A}/date(id: *), d)) = 2 then {A}/rate(id: \"x\") else {B}/rate(id: \"x\")");
    a.formula(&format!("{A}/way_n"), &counted, BY_DAY);
    for f in ["way", "way_n"] {
        is(&a, f, D1, "2", "the rate here").await;
    }
    a.put_value(&format!("{A}/date"), &id("a"), d(D2), &tx(2));
    for f in ["way", "way_n"] {
        is(&a, f, D1, "2", "the rate there, which is equal").await;
    }
    b.put_value(&format!("{B}/rate"), &id("x"), n("99"), &tx(3));
    after_the_lifetime().await;
    for f in ["way", "way_n"] {
        is(&a, f, D1, "99", "the rate there changed").await;
    }
}
