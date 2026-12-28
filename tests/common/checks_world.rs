//! The world of the tests of the checks beside a figure (SPEC 16.10, 5.5; provisional; BRIEF-checks.md; written before the source and
//! not compiled here). Included by `#[path]` next to `common/calculus.rs` and `common/crworld.rs`, as their helpers are used.
//!
//! Names under `<host>/scratch_books`. The class `ledger` (key `account`), over the four days D1..D4:
//!
//! * recorded: `row(day, n)` what was entered, `bank(day)` what the statement says was moved, `noted(day)` the exact difference that
//!   somebody has explained;
//! * `movement(day)` = the sum of the rows of the day, `balance()` = the sum of the movements of all days, `turnover()` = the sum of the
//!   rows read directly, which passes no day;
//! * `bank_agrees(day)`, the check of `movement`: `agreed` when the movement is the bank's, `explained` when `noted` is exactly the
//!   difference, else `not_agreed`; without a statement it has no value.
//!
//! The class `vat` (key `company`): recorded `sale(quarter, n)` and `filed(quarter)`, `box(quarter)` = the sum of the sales, and
//! `as_filed(quarter)`, the check of `box` and of the recorded `filed`.
//!
//! The class `tax_ledger`, built on `ledger`: `movement` = the parent's and the recorded `correction(day)`.
//!
//! Functions: `year(account)` = its balance and the box of its first quarter; `both()` = two balances; `named(checks)` = the
//! balance of the account that the argument `checks` names; `gated(account)` = the balance, or a stop above 1000.
//!
//! | account | movement, D1..D4 | bank | noted | its days say |
//! |---|---|---|---|---|
//! | 1200 | 100, 250, 1200, 7 | 100, 200, 1250, none | 50 on D2 | agreed, explained, not agreed, not checked |
//! | 1000 | 10, 20, 0, 0 | the same | | all agreed |
//! | 2000 | 15, 0, 0, 0 | 10, 0, 0, 0 | 5 on D1 | explained, and three agreed |
//! | 3000 | 8, 0, 0, 0 | none | | not checked, all four |
#![allow(dead_code)]

use datumesh_http::Config;
use serde_json::{json, Value};

use crate::calculus::Reply;
use crate::common::lite::{Lite, HOST, NOW};
use crate::common::pub031::keys;
use crate::common::readpath::{build_served, Served};
use crate::common::world::call_path;
use crate::crworld::{class_hash, formula_line, publish};

pub const DAYS: [&str; 4] = ["2026-03-01", "2026-03-02", "2026-03-03", "2026-03-04"];
pub const D1: &str = DAYS[0];
pub const D2: &str = DAYS[1];
pub const D3: &str = DAYS[2];
pub const D4: &str = DAYS[3];

pub const OPEN: &str = "CC0-1.0";
/// Not one of the open licences: a computed cell over a cell under it is refused unless it is declared.
pub const RESTRICTED: &str = "https://mesh-test.datumesh.com/licences/restricted";

/// The time of the classes `ledger` and `vat`; all the rest is published at [`NOW`].
pub const FIRST: &str = "2026-11-15T11:59:59.000000Z";
/// Between [`NOW`] and the mesh's now: an instant as of which all is there and which has passed.
pub const PASSED: &str = "2026-11-15T18:00:00.000000Z";

const STR: &str = r#"{"type":"string","valid":false}"#;
const NUM: &str = r#"{"type":"number","unit":"1"}"#;

pub const AGREES: &str = r#"if this.movement(day) = this.bank(day) then "agreed" else if otherwise(sum(this.noted(day: [day..day])), 0) = this.movement(day) - this.bank(day) then "explained" else "not_agreed""#;
/// The movement of a day over its rows. A mesh reads no list of another mesh's recorded cells, so the books that another mesh reads have
/// [`ONE_ROW`].
pub const ROWS: &str = "sum(this.row(day: day, n: *))";
pub const ONE_ROW: &str = "this.row(day: day, n: 1) * 1";

// ---- signatures and lines -------------------------------------------------------------------------------------------------

fn day() -> String {
    format!(r#"{{"extent":{{"hi":"{D4}","lo":"{D1}"}},"type":"date","valid":false}}"#)
}

fn quarter() -> &'static str {
    r#"{"extent":{"hi":"1000","lo":"1"},"type":"number","unit":"1","valid":false}"#
}

fn n() -> &'static str {
    r#"{"type":"number","unit":"1","valid":false}"#
}

/// A signature: its arguments in order, each with its declaration, and what it returns.
pub fn sig(args: &[(&str, &str)], returns: &str) -> Value {
    let list: Vec<String> = args.iter().map(|(k, t)| format!("\"{k}\":{t}")).collect();
    let order: Vec<String> = args.iter().map(|(k, _)| format!("\"{k}\"")).collect();
    let text = format!(r#"{{"args":{{{}}},"order":[{}],"returns":{returns}}}"#, list.join(","), order.join(","));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

pub fn account_sig() -> Value {
    account_sig_of(NUM)
}

pub fn account_sig_of(returns: &str) -> Value {
    sig(&[("account", STR)], returns)
}

pub fn day_sig(returns: &str) -> Value {
    sig(&[("account", STR), ("day", &day())], returns)
}

fn quarter_sig(returns: &str) -> Value {
    sig(&[("company", STR), ("quarter", quarter())], returns)
}

pub fn stored(signature: Value) -> Value {
    json!({ "stored": signature })
}

pub fn formula(source: &str, signature: Value) -> Value {
    json!({"formula": source, "signature": signature})
}

/// A class line. `key`: its one key (a string), or none for a class built on `parent` (a class hash).
pub fn class_line(
    name: &str,
    key: Option<&str>,
    parent: Option<&str>,
    methods: Vec<(&str, Value)>,
    checked_by: Option<Value>,
) -> String {
    let host = name.split('/').next().unwrap();
    let methods: serde_json::Map<String, Value> = methods.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    let mut d = json!({"keys": {}, "order": [], "methods": methods,
        "steward": {"namespace": host, "process": format!("https://{host}/classes/change")}});
    if let Some(k) = key {
        d["keys"][k] = json!({"key_normalisation": "none", "type": "string"});
        d["order"] = json!([k]);
    }
    if let Some(p) = parent {
        d["parent"] = json!(p);
    }
    if let Some(c) = checked_by {
        d["checked_by"] = c;
    }
    json!({"class": name, "descriptor": d}).to_string()
}

pub fn ledger_methods(movement: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("row", stored(sig(&[("account", STR), ("day", &day()), ("n", n())], NUM))),
        ("bank", stored(day_sig(NUM))),
        ("noted", stored(day_sig(NUM))),
        ("movement", formula(movement, day_sig(NUM))),
        ("balance", formula("sum(this.movement(day: *))", account_sig())),
        ("turnover", formula("sum(this.row(day: *, n: *))", account_sig())),
        ("bank_agrees", formula(AGREES, day_sig("\"string\""))),
    ]
}

pub fn ledger_checks() -> Value {
    json!({"movement": ["bank_agrees"]})
}

/// The class `ledger` under `ns`, with its check or, to compare with, without.
pub fn ledger_line(ns: &str, movement: &str, checked: bool) -> String {
    // Another mesh's rows are not read as a list, so there is no `turnover` in the books that another mesh reads.
    let mut methods = ledger_methods(movement);
    methods.retain(|(m, _)| *m != "turnover" || movement == ROWS);
    class_line(&format!("{ns}/ledger"), Some("account"), None, methods, checked.then(ledger_checks))
}

pub fn vat_line(ns: &str, checked: bool) -> String {
    let by = json!({"box": ["as_filed"], "filed": ["as_filed"]});
    let as_filed = r#"if this.box(quarter) = this.filed(quarter) then "agreed" else "not_agreed""#;
    let methods = vec![
        ("sale", stored(sig(&[("company", STR), ("quarter", quarter()), ("n", n())], NUM))),
        ("filed", stored(quarter_sig(NUM))),
        ("box", formula("sum(this.sale(quarter: quarter, n: *))", quarter_sig(NUM))),
        ("as_filed", formula(as_filed, quarter_sig("\"string\""))),
    ];
    class_line(&format!("{ns}/vat"), Some("company"), None, methods, checked.then_some(by))
}

/// `tax_ledger` over the class with the hash `parent`.
pub fn tax_ledger_line(ns: &str, parent: &str) -> String {
    let methods = vec![
        ("correction", stored(day_sig(NUM))),
        ("movement", formula("super.movement(day) + sum(this.correction(day: [day..day]))", day_sig(NUM))),
    ];
    class_line(&format!("{ns}/tax_ledger"), None, Some(parent), methods, None)
}

/// A cell line of the recorded function `f`, under `licence`.
pub fn line(ns: &str, f: &str, args: &[(&str, &str, &str)], value: (&str, &str), licence: &str) -> String {
    let a: serde_json::Map<String, Value> =
        args.iter().map(|(k, t, v)| (k.to_string(), json!({"type": t, "value": v}))).collect();
    json!({"cell": {"fn": format!("{ns}/{f}"), "args": a}, "licence": licence, "summary": "Synthetic test data.",
        "value": {"type": value.0, "value": value.1}})
    .to_string()
}

pub fn row(ns: &str, account: &str, day: &str, n: &str, v: &str) -> String {
    let args = [("account", "string", account), ("day", "date", day), ("n", "number", n)];
    line(ns, "ledger/row", &args, ("number", v), OPEN)
}

/// A recorded number of an account and a day: `bank`, `noted` or, of the class built on it, `correction`.
pub fn of_day(ns: &str, f: &str, account: &str, day: &str, v: &str) -> String {
    line(ns, f, &[("account", "string", account), ("day", "date", day)], ("number", v), OPEN)
}

pub fn bank(ns: &str, account: &str, day: &str, v: &str) -> String {
    of_day(ns, "ledger/bank", account, day, v)
}

pub fn noted(ns: &str, account: &str, day: &str, v: &str) -> String {
    of_day(ns, "ledger/noted", account, day, v)
}

pub fn sale(ns: &str, company: &str, quarter: &str, n: &str, v: &str) -> String {
    let args = [("company", "string", company), ("quarter", "number", quarter), ("n", "number", n)];
    line(ns, "vat/sale", &args, ("number", v), OPEN)
}

pub fn filed(ns: &str, company: &str, quarter: &str, v: &str) -> String {
    line(ns, "vat/filed", &[("company", "string", company), ("quarter", "number", quarter)], ("number", v), OPEN)
}

/// The recorded cells of the account 1200 with one row to a day, for the books that another mesh reads.
pub fn one_row_cells(ns: &str) -> Vec<String> {
    vec![
        row(ns, "1200", D1, "1", "100"),
        row(ns, "1200", D2, "1", "250"),
        row(ns, "1200", D3, "1", "1200"),
        row(ns, "1200", D4, "1", "7"),
        bank(ns, "1200", D1, "100"),
        bank(ns, "1200", D2, "200"),
        bank(ns, "1200", D3, "1250"),
        noted(ns, "1200", D2, "50"),
    ]
}

pub fn cells(ns: &str) -> Vec<String> {
    let mut v = one_row_cells(ns);
    // Two rows on the first day.
    v[0] = row(ns, "1200", D1, "1", "60");
    v.push(row(ns, "1200", D1, "2", "40"));
    for (day, x) in [(D1, "10"), (D2, "20"), (D3, "0"), (D4, "0")] {
        v.push(bank(ns, "1000", day, x));
    }
    v.extend([row(ns, "1000", D1, "1", "10"), row(ns, "1000", D2, "1", "20")]);
    for (day, x) in [(D1, "10"), (D2, "0"), (D3, "0"), (D4, "0")] {
        v.push(bank(ns, "2000", day, x));
    }
    v.extend([row(ns, "2000", D1, "1", "15"), noted(ns, "2000", D1, "5"), row(ns, "3000", D1, "1", "8")]);
    v.extend([sale(ns, "1200", "1", "1", "30"), sale(ns, "1200", "1", "2", "12"), filed(ns, "1200", "1", "42")]);
    v.extend([sale(ns, "1200", "2", "1", "10"), filed(ns, "1200", "2", "9")]);
    v.extend([sale(ns, "1000", "1", "1", "5"), filed(ns, "1000", "1", "5")]);
    v
}

pub fn figures(ns: &str) -> Vec<String> {
    let one = account_sig().to_string();
    let balance = |a: &str| format!("{ns}/ledger/balance(account: {a})");
    vec![
        formula_line(
            &format!("{ns}/year"),
            &format!("{} + {ns}/vat/box(company: account, quarter: 1)", balance("account")),
            &one,
        ),
        formula_line(
            &format!("{ns}/both"),
            &format!("{} + {}", balance("\"1200\""), balance("\"1000\"")),
            &sig(&[], NUM).to_string(),
        ),
        formula_line(
            &format!("{ns}/named"),
            &format!("{} * 1", balance("checks")),
            &sig(&[("checks", STR)], NUM).to_string(),
        ),
        formula_line(
            &format!("{ns}/gated"),
            &format!("if {0} > 1000 then stop(\"{TOO_HIGH}\") else {0}", balance("account")),
            &one,
        ),
    ]
}

pub const TOO_HIGH: &str = "The balance is too high: ask balance";

// ---- the world served -------------------------------------------------------------------------------------------------------

pub const PFX: &str = "mesh-test.datumesh.com/scratch_books";

/// The full name of a function of the world.
pub fn at(f: &str) -> String {
    format!("{PFX}/{f}")
}

/// The whole world in a store, its classes with their checks or without.
pub fn books(label: &str, checked: bool) -> Lite {
    let lite = Lite::new(label);
    let first = [ledger_line(PFX, ROWS, checked), vat_line(PFX, checked)];
    publish(&lite, "first.jsonl", &first, FIRST).unwrap_or_else(|e| panic!("the classes: {e}"));
    let mut then = vec![tax_ledger_line(PFX, &class_hash(&lite, &at("ledger")))];
    then.extend(figures(PFX));
    then.extend(cells(PFX));
    then.push(of_day(PFX, "tax_ledger/correction", "1200", D3, "50"));
    publish(&lite, "then.jsonl", &then, NOW).unwrap_or_else(|e| panic!("the cells: {e}"));
    lite
}

/// Time enough and no limit of requests: both have tests of their own.
pub fn at_ease(c: &mut Config) {
    c.budget = std::time::Duration::from_secs(60);
    c.rate.enabled = false;
}

pub async fn serve_with(lite: Lite, base: Option<Config>, cfg: impl FnOnce(&mut Config)) -> Served {
    build_served(lite, base, |c| {
        at_ease(c);
        cfg(c);
    })
    .await
}

pub async fn world(label: &str) -> Served {
    serve_with(books(label, true), None, |_| {}).await
}

/// The configuration of `host` whose limit of the walk is `n` cells. The name of the setting is the source's to choose: every
/// variable that is asked for and has CHECKS in its name is answered with it.
pub fn limited(host: &str, n: u64) -> Config {
    let asked = std::cell::Cell::new(false);
    let c = Config::from_vars(|k| {
        if k == "DATUMESH_HOST" {
            return Some(host.to_string());
        }
        k.contains("CHECKS").then(|| {
            asked.set(true);
            n.to_string()
        })
    })
    .unwrap_or_else(|e| panic!("a limit of {n}: {e}"));
    assert!(asked.get(), "no setting for the walk's limit: no variable with CHECKS in its name was asked for");
    c
}

// ---- asking -----------------------------------------------------------------------------------------------------------------

/// `/cell/<f>?<query>`.
pub fn cell(f: &str, query: &str) -> String {
    format!("/cell/{}?{query}", at(f))
}

pub fn slice(f: &str, query: &str) -> String {
    format!("/slice/{}?{query}", at(f))
}

/// The path with the question for the checks at its end.
pub fn asking(path: &str) -> String {
    format!("{path}{}dm_checks=1", if path.contains('?') { "&" } else { "?" })
}

/// A call as a path of `/cell`.
pub fn call(text: &str) -> String {
    format!("/cell/{}", call_path(text))
}

pub fn text(r: &Reply) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}

/// The canonical call of `f` of an account and a day.
pub fn day_call(ns: &str, f: &str, account: &str, day: &str) -> String {
    format!(r#"{ns}/{f}(account: "{account}", day: {day})"#)
}

/// The call of the check that does not agree in the account 1200.
pub fn third_day() -> String {
    day_call(PFX, "ledger/bank_agrees", "1200", D3)
}

/// The member `checks` exactly: how many are agreed, explained, not agreed and not checked, and the calls that do not agree.
pub fn said(counts: [u64; 4], first: &[String]) -> Value {
    let [agreed, explained, not_agreed, not_checked] = counts;
    let status = match counts {
        [_, _, 1.., _] => "not_agreed",
        [_, _, _, 1..] => "not_checked",
        [_, 1.., _, _] => "explained",
        [1.., _, _, _] => "agreed",
        _ => "no_check",
    };
    let mut v = json!({"agreed": agreed, "explained": explained, "not_agreed": not_agreed, "not_checked": not_checked, "status": status});
    if not_agreed > 0 {
        v["first_not_agreed"] = json!(first);
    }
    v
}

/// What the balance of 1200 says: one day of each kind.
pub fn of_1200() -> Value {
    said([1, 1, 1, 1], &[third_day()])
}

/// What the figure of the year of 1200 says: the four days, and the box as filed.
pub fn of_the_year() -> Value {
    said([2, 1, 1, 1], &[third_day()])
}

/// `GET path`, which has the figure `value` and says exactly `checks`.
pub async fn says(m: &Served, path: &str, value: &str, checks: &Value, what: &str) -> Reply {
    let r = m.get_any(path).await;
    assert_eq!(r.status, 200, "{what}: {path}: {}", text(&r));
    assert_eq!(r.json["receipt"]["value"], value, "{what}: {path}: {}", text(&r));
    assert_eq!(&r.json["checks"], checks, "{what}: {path}: {}", text(&r));
    r
}

/// `GET path` as a reader with the key `token`.
pub async fn get_as(m: &Served, path: &str, token: Option<&str>) -> (Reply, reqwest::header::HeaderMap) {
    let mut b = m.http.get(format!("{}{path}", m.base));
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let r = b.send().await.unwrap();
    let (status, headers) = (r.status().as_u16(), r.headers().clone());
    let body = r.bytes().await.unwrap().to_vec();
    let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (Reply { status, body, json }, headers)
}

/// The JSON without the member `checks` at its top.
pub fn without(v: &Value) -> Value {
    let mut v = v.clone();
    v.as_object_mut().expect("an object").remove("checks");
    v
}

/// The answer as a client that asked for the checks reads it (core's `check_answer`), for `cell` (an object of 4.4).
pub fn read_by_core(m: &Served, r: &Reply, cell: &Value, asof: Option<&str>) -> datumesh_core::Answer {
    let req = datumesh_core::Request::new(&crate::calculus::core_id(cell), asof).unwrap().with_checks();
    datumesh_core::check_answer(r.status, &r.body, &keys(&m.lite), &req)
        .unwrap_or_else(|e| panic!("check_answer: {e}: {}", text(r)))
}

/// Records `lines` at `when` through a handle of its own on the store, as a feed's process does.
pub fn feed(m: &Served, lines: &[String], when: &'static str) {
    let f = crate::common::pub031::write(&m.lite, &format!("feed-{when}.jsonl"), lines);
    let store = datumesh_store::SqliteStore::open(m.lite.path("store.db")).unwrap();
    let opts = crate::common::pub031::opts(when);
    datumesh_http::publish::publish_stored_with(&store, &m.lite.key, HOST, &[HOST.to_string()], &f, &opts)
        .unwrap_or_else(|e| panic!("feed refused: {e}"));
}

// ---- a mesh of its own database ----------------------------------------------------------------------------------------------

/// When the books of a [`Node`](crate::common::Node) are published: the classes, the cells, a change.
pub const N1: &str = "2026-03-02T09:00:00.000000Z";
pub const N2: &str = "2026-03-03T09:00:00.000000Z";
pub const N3: &str = "2026-03-04T09:00:00.000000Z";

/// The namespace of the books of `host`.
pub fn ns_of(host: &str) -> String {
    format!("{host}/scratch_books")
}

/// Publishes `lines` into the node's store at `when`, as its own process of publishing does.
pub fn publish_on(node: &crate::common::Node, lines: &[String], when: &'static str) {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path = crate::common::out_dir().join(format!("checks-{}-{n}.jsonl", std::process::id()));
    std::fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    let opts = crate::common::pub031::opts(when);
    let own = [node.host.clone()];
    let done = crate::common::bl(|| {
        datumesh_http::publish::publish_stored_with(&*node.store, &node.key, &node.host, &own, &path, &opts)
    });
    let _ = std::fs::remove_file(&path);
    done.unwrap_or_else(|e| panic!("publish on {}: {e}", node.host));
}

/// The books of a node, one row to a day: `ledger` and `vat`, and the cells of the account 1200.
pub fn books_on(node: &crate::common::Node) {
    let ns = ns_of(&node.host);
    publish_on(node, &[ledger_line(&ns, ONE_ROW, true), vat_line(&ns, true)], N1);
    publish_on(node, &one_row_cells(&ns), N2);
}

/// A response's JSON.
pub fn js(r: &crate::common::Resp) -> Value {
    serde_json::from_slice(&r.body).unwrap_or_else(|e| panic!("not JSON ({e}): {}", r.text()))
}
