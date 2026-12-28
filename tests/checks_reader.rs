//! The checks beside a figure: who is told what, and how much of a way is looked at (SPEC 16.10 "What a reader may see" and "When not
//! everything can be looked at", 5.5, 8.5; provisional; BRIEF-checks.md). Written from the specification before the source, NOT
//! compiled or run here. The world is `common/checks_world.rs`: of the balance of 1200 one day each is agreed, explained, not agreed
//! and not checked.
//!
//! 1. a reader without the permission for the check: each of its cells is `not_checked`, none is named in any member, by the cell, the
//!    page, the batch, the what-if and the calculation; the reader who has it is told all of it, in whatever order the two ask;
//! 2. the same for a check that has a price;
//! 3. a check over a cell under a restricted licence that is not declared: `not_checked`, not named, and the figure is given;
//! 4. an answer with checks is for this reader only: never `public`, no `ETag`, also as of a past instant and where nobody has a
//!    policy; the answer without them keeps its headers;
//! 5. a limit of the walk: the whole answer, or one that says it is not whole. A part is never `agreed`, `explained` or `no_check`,
//!    and says nothing that the whole does not.

#[path = "common/calculus.rs"]
mod calculus;
#[path = "common/checks_world.rs"]
mod checks_world;
mod common;
#[path = "common/crworld.rs"]
mod crworld;

use calculus::Reply;
use checks_world as w;
use checks_world::{asking, at, get_as, said, says, D3};
use common::lite::HOST;
use common::readpath::Served;
use common::ALICE;
use serde_json::{json, Value};

/// A mesh on which `rule` stands for the check of the ledger; alice has a key.
async fn with_rule(label: &str, rule: &str) -> Served {
    let policy = format!(r#"{{"{}":{rule}}}"#, at("ledger/bank_agrees"));
    w::serve_with(w::books(label, true), None, |c| {
        c.policy = datumesh_http::config::Policy::from_json(policy.as_bytes()).unwrap();
        c.api_keys.insert_hash(
            &datumesh_core::sha256_hex(ALICE.as_bytes()),
            datumesh_http::apikeys::Principal { id: "alice".into(), per_minute: None },
        );
    })
    .await
}

async fn post_as(m: &Served, path: &str, body: &Value, token: Option<&str>) -> (Reply, reqwest::header::HeaderMap) {
    let mut b = m
        .http
        .post(format!("{}{path}", m.base))
        .header("content-type", "application/json")
        .body(serde_json::to_vec(body).unwrap());
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let r = b.send().await.unwrap();
    let (status, headers) = (r.status().as_u16(), r.headers().clone());
    let body = r.bytes().await.unwrap().to_vec();
    let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (Reply { status, body, json }, headers)
}

/// The answer may be kept by nobody but the reader.
fn for_this_reader_only(h: &reqwest::header::HeaderMap, what: &str) {
    let cache = h.get("cache-control").and_then(|v| v.to_str().ok()).unwrap_or_else(|| panic!("{what}: {h:?}"));
    assert!(cache.contains("no-store") || cache.contains("private"), "{what}: {cache}");
    assert!(!cache.contains("public") && !cache.contains("immutable"), "{what}: {cache}");
    assert!(h.get("etag").is_none(), "{what}: an ETag would give it to the next reader: {h:?}");
}

fn balance() -> String {
    w::cell("ledger/balance", "account=1200")
}

/// What a reader hears who may not see the check of the ledger: four days that are not checked.
fn withheld() -> Value {
    said([0, 0, 0, 4], &[])
}

/// All the ways to ask for the balance of 1200 and its checks, for one reader: what each says, exactly `want`.
async fn every_way(m: &Served, token: Option<&str>, want: &Value, what: &str) {
    let named = want.get("first_not_agreed").is_some();
    let call = format!(r#"{}(account: "1200")"#, at("ledger/balance"));
    let check = |r: &Reply, h: &reqwest::header::HeaderMap, got: &Value, way: &str| {
        assert_eq!(got, want, "{what}: {way}: {}", w::text(r));
        assert_eq!(w::text(r).contains("bank_agrees"), named, "{what}: {way}: named or not: {}", w::text(r));
        for_this_reader_only(h, &format!("{what}: {way}"));
    };
    let past = format!("{}&asof={}", balance(), w::PASSED);
    for path in [balance(), past, w::call(&call)] {
        let (r, h) = get_as(m, &asking(&path), token).await;
        assert_eq!((r.status, r.json["receipt"]["value"].as_str()), (200, Some("1557")), "{what}: {}", w::text(&r));
        check(&r, &h, &r.json["checks"], "a cell");
    }
    let items = json!([format!("{call}?dm_checks=1"), call]);
    let (r, h) = post_as(m, "/cells", &items, token).await;
    check(&r, &h, &r.json[0]["envelope"]["checks"], "a batch");
    assert!(r.json[1]["envelope"].get("checks").is_none(), "{what}: {}", w::text(&r));
    // A scenario that changes another account's row says what the figure says.
    let row = format!(r#"{}(account: "1000", day: {D3}, n: 1)"#, at("ledger/row"));
    let overrides = json!([{"cell": row, "value": {"type": "number", "value": "3"}}]);
    let body = json!({"cell": call, "overrides": overrides, "checks": true});
    let (r, h) = post_as(m, "/whatif", &body, token).await;
    check(&r, &h, &r.json["checks"], "a what-if");
    let body = json!({"cells": [call], "overrides": overrides, "checks": true});
    let (r, h) = post_as(m, "/whatif", &body, token).await;
    check(&r, &h, &r.json[0]["envelope"]["checks"], "a what-if of many");
    let (r, h) = post_as(m, "/x/calc", &json!({"formula": format!("{call} * 2"), "checks": true}), token).await;
    let answer = r.json.get("calculation").filter(|a| a.get("checks").is_some()).unwrap_or(&r.json).clone();
    check(&r, &h, &answer["checks"], "a calculation");
}

/// What each day of 1200 says in a page, in the order of the days: how it ended, one letter each.
async fn page(m: &Served, token: Option<&str>) -> Vec<Value> {
    let path = asking(&w::slice("ledger/movement", "account=1200&day=*"));
    let (r, h) = get_as(m, &path, token).await;
    assert_eq!(r.status, 200, "{}", w::text(&r));
    for_this_reader_only(&h, "a page");
    r.json["members"].as_array().unwrap().iter().map(|x| x["checks"].clone()).collect()
}

async fn two_readers(m: &Served) {
    // The premise: the check is refused to the one and given to the other, and the figure to both.
    let check = w::cell("ledger/bank_agrees", &format!("account=1200&day={D3}"));
    assert_eq!(get_as(m, &asking(&check), None).await.0.status, 403);
    assert_eq!(get_as(m, &check, Some(ALICE)).await.0.json["receipt"]["value"], "not_agreed");
    let whole = [
        said([1, 0, 0, 0], &[]),
        said([0, 1, 0, 0], &[]),
        said([0, 0, 1, 0], &[w::third_day()]),
        said([0, 0, 0, 1], &[]),
    ];
    let none = vec![said([0, 0, 0, 1], &[]); 4];
    for turn in ["the first turn", "the second turn"] {
        every_way(m, Some(ALICE), &w::of_1200(), &format!("alice, {turn}")).await;
        assert_eq!(page(m, Some(ALICE)).await, whole, "alice, {turn}");
        every_way(m, None, &withheld(), &format!("nobody, {turn}")).await;
        assert_eq!(page(m, None).await, none, "nobody, {turn}");
    }
}

// ---- 1 and 2. the permission ----------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_that_the_reader_may_not_see_is_not_checked_and_not_named() {
    let m = with_rule("cr-reader", r#"{"principals":["alice"]}"#).await;
    two_readers(&m).await;
    // The reader without it asks first.
    let m = with_rule("cr-reader-first", r#"{"principals":["alice"]}"#).await;
    every_way(&m, None, &withheld(), "nobody, first of all").await;
    every_way(&m, Some(ALICE), &w::of_1200(), "alice, after nobody").await;
    // The other class has no rule, and is told: the box of the year is as filed.
    let year = asking(&w::cell("year", "account=1200"));
    says(&m, &year, "1599", &said([1, 0, 0, 4], &[]), "the box is told, the days are not").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_that_has_a_price_is_not_checked_and_not_named() {
    let m = with_rule("cr-price", r#"{"price":{"amount":"0.01","currency":"EUR"}}"#).await;
    let check = w::cell("ledger/bank_agrees", &format!("account=1200&day={D3}"));
    assert_eq!(get_as(&m, &check, None).await.0.status, 402, "the premise");
    every_way(&m, None, &withheld(), "a price").await;
    // An account whose days all agree is not said to agree.
    let r = says(&m, &asking(&w::cell("ledger/balance", "account=1000")), "30", &withheld(), "all agree").await;
    assert!(!w::text(&r).contains("bank_agrees"), "{}", w::text(&r));
}

/// A figure that the reader may not have is refused, asked with the checks as without.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_figure_that_is_refused_says_nothing_of_its_checks() {
    let policy = format!(r#"{{"{}":{{"principals":["alice"]}}}}"#, at("ledger/balance"));
    let m = w::serve_with(w::books("cr-figure", true), None, |c| {
        c.policy = datumesh_http::config::Policy::from_json(policy.as_bytes()).unwrap();
    })
    .await;
    let (plain, asked) = (m.get_any(&balance()).await, m.get_any(&asking(&balance())).await);
    assert_eq!((plain.status, asked.status), (403, 403), "{}", w::text(&asked));
    assert_eq!(asked.json, plain.json);
    let body = json!({"formula": format!(r#"{}(account: "1200")"#, at("ledger/balance")), "checks": true});
    let (r, _) = post_as(&m, "/x/calc", &body, None).await;
    assert_eq!((r.status, r.json.get("checks")), (403, None), "{}", w::text(&r));
}

// ---- 3. the licence ---------------------------------------------------------------------------------------------------------------

/// The statement of the third day is under a restricted licence: the check over it is nobody's to have, the movement is everyone's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_over_a_restricted_cell_is_not_checked_and_the_figure_is_given() {
    let m = w::world("cr-licence").await;
    says(&m, &asking(&balance()), "1557", &w::of_1200(), "before").await;
    let args = [("account", "string", "1200"), ("day", "date", D3)];
    let line = w::line(w::PFX, "ledger/bank", &args, ("number", "1250"), w::RESTRICTED);
    w::feed(&m, &[line], "2026-11-15T12:00:02.000000Z");
    let check = m.get_any(&w::cell("ledger/bank_agrees", &format!("account=1200&day={D3}"))).await;
    assert_eq!(check.status, 403, "the premise: the check is refused: {}", w::text(&check));
    let r = says(&m, &asking(&balance()), "1557", &said([1, 1, 0, 2], &[]), "the third day is not told").await;
    assert!(!w::text(&r).contains("bank_agrees"), "{}", w::text(&r));
    assert_eq!(r.json["receipt"]["licence"], w::OPEN, "the check's licence is not the figure's");
}

// ---- 4. caches ----------------------------------------------------------------------------------------------------------------------

/// No policy at all: an answer with checks is still nobody else's, the one without them keeps the headers it had, whichever is first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_with_checks_is_never_public() {
    let m = w::world("cr-cache").await;
    let passed = w::PASSED;
    let paths = [
        balance(),
        format!("{}&asof={passed}", balance()),
        w::cell("ledger/turnover", &format!("account=1200&asof={passed}")),
        w::cell("ledger/bank", &format!("account=1200&day={D3}&asof={passed}")),
        w::slice("ledger/movement", "account=1200&day=*"),
        w::slice("ledger/movement", &format!("account=1200&day=*&asof={passed}")),
        w::slice("ledger/bank", &format!("account=1200&day=*&asof={passed}")),
    ];
    for path in &paths {
        let (r, asked) = get_as(&m, &asking(path), None).await;
        assert_eq!(r.status, 200, "{path}: {}", w::text(&r));
        for_this_reader_only(&asked, path);
        let (_, plain) = get_as(&m, path, None).await;
        let of = |h: &reqwest::header::HeaderMap| h["cache-control"].to_str().unwrap().to_string();
        assert!(of(&plain).contains("public"), "{path}: without the checks as before: {}", of(&plain));
        let (_, again) = get_as(&m, &asking(path), None).await;
        for_this_reader_only(&again, path);
    }
}

// ---- 5. the limit --------------------------------------------------------------------------------------------------------------------

/// `part` says no more than `whole`: no count above it, no call that is not among its calls, and no word that a part cannot have.
fn a_part_of(part: &Value, whole: &Value, what: &str) {
    assert_eq!(part["unfinished"], json!(true), "{what}: {part}");
    let n = |v: &Value, k: &str| v[k].as_u64().unwrap_or_else(|| panic!("{what}: {k}: {v}"));
    for k in ["agreed", "explained", "not_agreed"] {
        assert!(n(part, k) <= n(whole, k), "{what}: {k}: {part} of {whole}");
    }
    let all =
        |v: &Value| ["agreed", "explained", "not_agreed", "not_checked"].into_iter().map(|k| n(v, k)).sum::<u64>();
    assert!(all(part) <= all(whole), "{what}: more checks than there are: {part} of {whole}");
    let word = if n(part, "not_agreed") > 0 { "not_agreed" } else { "not_checked" };
    assert_eq!(part["status"], word, "{what}: {part}");
    let calls = |v: &Value| v["first_not_agreed"].as_array().cloned().unwrap_or_default();
    assert!(calls(part).iter().all(|c| calls(whole).contains(c)), "{what}: {part} of {whole}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_way_that_is_too_long_is_never_said_to_agree() {
    let wholes = [
        (w::cell("ledger/balance", "account=1000"), "30", said([4, 0, 0, 0], &[])),
        (w::cell("ledger/balance", "account=2000"), "15", said([3, 1, 0, 0], &[])),
        (balance(), "1557", w::of_1200()),
        (w::cell("year", "account=1000"), "35", said([5, 0, 0, 0], &[])),
        (w::cell("year", "account=1200"), "1599", w::of_the_year()),
    ];
    let mut parts = 0;
    for limit in [1u64, 2, 3, 4, 5, 6, 7, 1000] {
        let m =
            w::serve_with(w::books(&format!("cr-limit-{limit}"), true), Some(w::limited(HOST, limit)), |_| {}).await;
        for (path, value, whole) in &wholes {
            // Twice: what the first question worked out may not make the second one a whole.
            for turn in ["first", "again"] {
                let what = format!("a limit of {limit}, {turn}: {path}");
                let r = m.get_any(&asking(path)).await;
                assert_eq!((r.status, r.json["receipt"]["value"].as_str()), (200, Some(*value)), "{what}");
                let got = &r.json["checks"];
                assert!(got.is_object(), "{what}: {}", w::text(&r));
                if got.get("unfinished").is_none() {
                    assert_eq!(got, whole, "{what}: it says it is whole");
                    assert!(limit > 1, "{what}: five cells are not looked at with a limit of one");
                } else {
                    a_part_of(got, whole, &what);
                    assert!(limit < 1000, "{what}: there are ten cells: {got}");
                    parts += 1;
                }
            }
        }
        // A page, a batch and a what-if have the same limit.
        let call = format!(r#"{}(account: "1000")"#, at("ledger/balance"));
        let batch = m.post_raw("/cells", serde_json::to_vec(&json!([format!("{call}?dm_checks=1")])).unwrap()).await;
        let row = format!(r#"{}(account: "1200", day: {D3}, n: 1)"#, at("ledger/row"));
        let overrides = json!([{"cell": row, "value": {"type": "number", "value": "3"}}]);
        let whatif = m.whatif(&json!({"cell": call, "overrides": overrides, "checks": true})).await;
        let calc = m.post_raw("/x/calc", serde_json::to_vec(&json!({"formula": call, "checks": true})).unwrap()).await;
        let calculated = calc.json.get("calculation").filter(|a| a.get("checks").is_some()).unwrap_or(&calc.json);
        for (way, got) in [
            ("a batch", &batch.json[0]["envelope"]["checks"]),
            ("a what-if", &whatif.json["checks"]),
            ("a calculation", &calculated["checks"]),
        ] {
            let what = format!("a limit of {limit}: {way}");
            match got.get("unfinished") {
                None => assert_eq!(*got, said([4, 0, 0, 0], &[]), "{what}"),
                Some(_) => a_part_of(got, &said([4, 0, 0, 0], &[]), &what),
            }
        }
    }
    assert!(parts > 0, "no limit was ever reached");
}

/// Where no class has a check there is nothing to look for: the answer is whole whatever the limit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_limit_does_not_matter_where_there_is_no_check() {
    let m = w::serve_with(w::books("cr-limit-bare", false), Some(w::limited(HOST, 1)), |_| {}).await;
    let none = said([0; 4], &[]);
    says(&m, &asking(&w::cell("year", "account=1200")), "1599", &none, "no check anywhere").await;
}
