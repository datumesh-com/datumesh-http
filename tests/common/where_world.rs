//! The world of the tests of the rows by value, `where(read, value)` (SPEC 15.13 "The rows whose value is this", 8.5;
//! provisional; BRIEF-where.md; written before the source and not compiled here). Included by `#[path]` next to
//! `common/calculus.rs`, as its helpers are used.
//!
//! Names under `scratch_where`. Recorded: `date(id)` and `amount(id)`, for the rows a (D1, 10), b (D1, 5) and c (D2, 7); no row
//! is on D3. Worked out, by the day `d`, whose three values are written as its `extent`:
//!
//! * `n(d)` how many rows have that date, `total(d)` the sum of the amounts at those rows, both by `where`;
//! * `n_all(d)` and `total_all(d)` the same by `filter` over every row: the control;
//! * `above(d)` = `total(d) + 1`, a figure above;
//! * `safe(d)` = `otherwise(total, -1)`.
#![allow(dead_code)]

use datumesh_http::publish::publish_stored_with;
use datumesh_store::SqliteStore;
use serde_json::{json, Value};

use crate::calculus::{formula_line, Reply};
use crate::common::lite::HOST;
use crate::common::pub031::{function_line, opts, write};
use crate::common::readpath::{serve_lite, Served};

pub const PFX: &str = "mesh-test.datumesh.com/scratch_where";
pub const DAYS: [&str; 3] = ["2026-03-01", "2026-03-02", "2026-03-03"];
pub const D1: &str = DAYS[0];
pub const D2: &str = DAYS[1];
pub const D3: &str = DAYS[2];
pub const OPEN: &str = "CC0-1.0";
/// Not one of the open licences: a figure over a cell under it is refused unless it is declared.
pub const RESTRICTED: &str = "https://mesh-test.datumesh.com/licences/restricted";

/// After the publish at `NOW` (12:00:00): the times of the feeds, and an instant before each.
pub const FEEDS: [&str; 6] = [
    "2026-11-15T12:00:02.000000Z",
    "2026-11-15T12:00:04.000000Z",
    "2026-11-15T12:00:06.000000Z",
    "2026-11-15T12:00:08.000000Z",
    "2026-11-15T12:00:10.000000Z",
    "2026-11-15T12:00:12.000000Z",
];
pub const BEFORE: [&str; 6] = [
    "2026-11-15T12:00:01.000000Z",
    "2026-11-15T12:00:03.000000Z",
    "2026-11-15T12:00:05.000000Z",
    "2026-11-15T12:00:07.000000Z",
    "2026-11-15T12:00:09.000000Z",
    "2026-11-15T12:00:11.000000Z",
];

const STR: &str = r#"{"type":"string","valid":false}"#;
const NUM1: &str = r#"{"type":"number","unit":"1"}"#;
const COUNT: &str = r#"{"type":"number","unit":"count"}"#;

/// The full name of a function of the world.
pub fn at(f: &str) -> String {
    format!("{PFX}/{f}")
}

pub fn id_sig(returns: &str) -> String {
    format!(r#"{{"args":{{"id":{STR}}},"order":["id"],"returns":{returns}}}"#)
}

pub fn day_sig(returns: &str) -> String {
    format!(
        r#"{{"args":{{"d":{{"extent":{{"hi":"{D3}","lo":"{D1}"}},"type":"date","valid":false}}}},"order":["d"],"returns":{returns}}}"#
    )
}

/// `where(date(id: *), d)`.
pub fn list() -> String {
    format!("where({}(id: *), d)", at("date"))
}

pub fn every_row() -> String {
    format!("filter({}(id: *), x -> x = d)", at("date"))
}

pub fn total_of(list: &str) -> String {
    format!("sum(for_each({}(id: *), {list}))", at("amount"))
}

fn cell(f: &str, id: &str, ty: &str, value: &str, licence: &str) -> String {
    json!({"cell": {"fn": at(f), "args": {"id": {"type": "string", "value": id}}}, "licence": licence,
        "summary": "Synthetic test data.", "value": {"type": ty, "value": value}})
    .to_string()
}

pub fn date(id: &str, day: &str) -> String {
    cell("date", id, "date", day, OPEN)
}

/// The row's date, under the restricted licence.
pub fn date_restricted(id: &str, day: &str) -> String {
    cell("date", id, "date", day, RESTRICTED)
}

pub fn amount(id: &str, v: &str) -> String {
    cell("amount", id, "number", v, OPEN)
}

pub fn amount_restricted(id: &str, v: &str) -> String {
    cell("amount", id, "number", v, RESTRICTED)
}

/// A withdrawal of the row's date.
pub fn date_withdrawn(id: &str) -> String {
    json!({"cell": {"fn": at("date"), "args": {"id": {"type": "string", "value": id}}}, "licence": OPEN,
        "summary": "Synthetic test data.", "withdrawn": "Recorded in error."})
    .to_string()
}

pub fn recorded_functions() -> Vec<String> {
    vec![function_line(&at("date"), &id_sig("\"date\""), None), function_line(&at("amount"), &id_sig(NUM1), None)]
}

pub fn three_rows() -> Vec<String> {
    vec![date("a", D1), date("b", D1), date("c", D2), amount("a", "10"), amount("b", "5"), amount("c", "7")]
}

pub fn formulas() -> Vec<String> {
    let line = |f: &str, body: &str, ret: &str| formula_line(&at(f), body, &day_sig(ret), None);
    vec![
        line("n", &format!("count({})", list()), COUNT),
        line("n_all", &format!("count({})", every_row()), COUNT),
        line("total", &total_of(&list()), NUM1),
        line("total_all", &total_of(&every_row()), NUM1),
        line("above", &format!("{}(d: d) + 1", at("total")), NUM1),
        line("safe", &format!("otherwise({}, -1)", total_of(&list())), NUM1),
    ]
}

pub fn world_lines() -> Vec<String> {
    let mut v = recorded_functions();
    v.extend(three_rows());
    v.extend(formulas());
    v
}

pub async fn world(label: &str) -> Served {
    // `every_way` asks more calculations than one address may in a minute: the limit has tests of its own.
    serve_lite(label, &world_lines(), None, |c| c.rate.calc_per_ip = 1_000_000).await
}

/// What a feed process does: a handle of its own on the store's file, the lines published at the k-th time. The mesh is not
/// told: it finds the change itself.
pub fn feed(m: &Served, k: usize, lines: &[String]) {
    let f = write(&m.lite, &format!("feed-{k}.jsonl"), lines);
    let store = SqliteStore::open(m.lite.path("store.db")).unwrap();
    publish_stored_with(&store, &m.lite.key, HOST, &[HOST.to_string()], &f, &opts(FEEDS[k]))
        .unwrap_or_else(|e| panic!("feed refused: {e}"));
}

pub fn cell_path(f: &str, day: &str) -> String {
    format!("/cell/{}?d={day}", at(f))
}

/// A call, as `/whatif` takes it.
pub fn call(f: &str, day: &str) -> String {
    format!("{}(d: {day})", at(f))
}

pub fn row(f: &str, id: &str) -> String {
    format!(r#"{}(id: "{id}")"#, at(f))
}

pub fn text(r: &Reply) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}

/// What an answer says, short enough to compare: the value of an `ok` answer, else its outcome and code. A `stale` answer is
/// told as such, so a value given with that word is never taken for the value of now.
pub fn said(status: u16, v: &Value) -> String {
    match v["outcome"].as_str() {
        Some("ok") if status == 200 => {
            v["receipt"]["value"].as_str().unwrap_or_else(|| panic!("no value: {v}")).to_string()
        }
        Some(o) => {
            let code = v["fault"].as_str().or(v["error"].as_str()).unwrap_or("");
            format!("{status} {o} {code}").trim_end().to_string()
        }
        None => panic!("{status}: no envelope: {v}"),
    }
}

pub async fn ask(m: &Served, f: &str, day: &str) -> String {
    let r = m.get_any(&cell_path(f, day)).await;
    said(r.status, &r.json)
}

pub async fn ask_asof(m: &Served, f: &str, day: &str, asof: &str) -> String {
    let r = m.get_any(&format!("{}&asof={asof}", cell_path(f, day))).await;
    said(r.status, &r.json)
}

/// The figure `f` of the three days by `POST /cells`.
pub async fn ask_batch(m: &Served, f: &str) -> Vec<String> {
    let uris: Vec<String> = DAYS.iter().map(|d| format!("{}?d={d}", at(f))).collect();
    let r = m.post_raw("/cells", serde_json::to_vec(&json!(uris)).unwrap()).await;
    assert_eq!(r.status, 200, "{}", text(&r));
    let items = r.json.as_array().unwrap_or_else(|| panic!("no array: {}", text(&r)));
    assert_eq!(items.len(), 3);
    items.iter().map(|i| said(i["status"].as_u64().unwrap() as u16, &i["envelope"])).collect()
}

/// The page of the figure `f` over its days: each day's value (none: left out), and how many were left out.
pub async fn ask_page(m: &Served, f: &str) -> (Vec<Option<String>>, u64) {
    let v = m.get(&format!("/slice/{}?d=*", at(f))).await;
    assert_eq!(v["outcome"], "ok", "{v}");
    let members = v["members"].as_array().unwrap_or_else(|| panic!("no members: {v}"));
    let of = |day: &str| {
        members
            .iter()
            .find(|x| x["receipt"]["cell"]["args"]["d"]["value"] == day)
            .map(|x| x["receipt"]["value"].as_str().unwrap().to_string())
    };
    (DAYS.iter().map(|d| of(d)).collect(), v["left_out"]["count"].as_u64().unwrap_or(0))
}

pub async fn calc(m: &Served, formula: &str) -> Reply {
    m.post_raw("/x/calc", serde_json::to_vec(&json!({ "formula": formula })).unwrap()).await
}

/// The value of a calculation, whose members stand at the top or under `calculation`.
pub fn calc_value(r: &Reply) -> String {
    assert_eq!(r.status, 200, "{}", text(r));
    let a = r.json.get("calculation").unwrap_or(&r.json);
    a["value"].as_str().unwrap_or_else(|| panic!("no value: {}", text(r))).to_string()
}

/// The figures of the three days, `n` and `total` as the rows say, asked in every way there is: the cell, the batch, the page and
/// the calculation by text, with the control by `filter` beside them, and the figure above first.
pub async fn every_way(m: &Served, n: [&str; 3], total: [&str; 3], what: &str) {
    for (i, day) in DAYS.iter().enumerate() {
        let above = (total[i].parse::<i64>().unwrap() + 1).to_string();
        for (f, want) in [("above", above.as_str()), ("safe", total[i]), ("total", total[i]), ("n", n[i])] {
            assert_eq!(ask(m, f, day).await, want, "{what}: {f} of {day}");
        }
        for (f, want) in [("total_all", total[i]), ("n_all", n[i])] {
            assert_eq!(ask(m, f, day).await, want, "{what}: the control {f} of {day}");
        }
        let counted = calc(m, &format!("count(where({}(id: *), {day}))", at("date"))).await;
        assert_eq!(calc_value(&counted), n[i], "{what}: a calculation, the rows of {day}");
        let summed = calc(m, &total_of(&list().replace(", d)", &format!(", {day})")))).await;
        assert_eq!(calc_value(&summed), total[i], "{what}: a calculation, the amounts of {day}");
        let read = calc(m, &format!("{} * 2", call("total", day))).await;
        let twice = (total[i].parse::<i64>().unwrap() * 2).to_string();
        assert_eq!(calc_value(&read), twice, "{what}: a calculation over the figure of {day}");
    }
    for (f, want) in [("n", n), ("total", total)] {
        assert_eq!(ask_batch(m, f).await, want, "{what}: the batch of {f}");
        let whole: Vec<Option<String>> = want.iter().map(|v| Some(v.to_string())).collect();
        assert_eq!(ask_page(m, f).await, (whole, 0), "{what}: the page of {f}");
    }
}
