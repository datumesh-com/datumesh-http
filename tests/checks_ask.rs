//! The checks beside a figure at the mesh (SPEC 16.10, 5.5, 5.6, 5.7; provisional; BRIEF-checks.md): `dm_checks=1` at `/cell`, `/slice` and
//! in a batch. Written from the specification before the source, NOT compiled or run here. The world and its table of what each
//! account says are `common/checks_world.rs`.
//!
//! 1. a cell, by its URI and as a call, pinned, as of an instant, without arguments: `checks` exactly, as core reads it, and the
//!    receipt is the one of the answer without it;
//! 2. each of the words of a status, a figure with no check on its way, a total that reads the rows directly, a recorded figure;
//! 3. without the question the bytes of every answer are those of the same books whose classes name no check, before the checks were
//!    asked and after;
//! 4. another value than 1, another place, twice, another spelling: refused as any `dm_` name is, never an answer without the word;
//! 5. an argument named `checks` is an argument;
//! 6. each member of a page has its own, the page has none, and so has the page that `next` names;
//! 7. in a batch each request asks for itself;
//! 8. a figure without a value has none: not covered, and a stop.

#[path = "common/calculus.rs"]
mod calculus;
#[path = "common/checks_world.rs"]
mod checks_world;
mod common;
#[path = "common/crworld.rs"]
mod crworld;

use calculus::{cell_json, core_slice_id, fn_hash, slice_json, Reply};
use checks_world as w;
use checks_world::{asking, at, said, says, D1, D2, D3, D4};
use common::lite::HOST;
use common::pub031::keys;
use common::readpath::Served;
use serde_json::{json, Value};

fn agreed(n: u64) -> Value {
    said([n, 0, 0, 0], &[])
}

fn no_check() -> Value {
    said([0; 4], &[])
}

/// The path of a call with the question at its end.
fn call_asking(text: &str, asof: Option<&str>) -> String {
    let path = w::call(text);
    asking(&asof.map_or(path.clone(), |t| format!("{path}?asof={t}")))
}

async fn batch(m: &Served, items: &[String]) -> Reply {
    m.post_raw("/cells", serde_json::to_vec(&json!(items)).unwrap()).await
}

// ---- 1 and 2. a cell ----------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cell_says_what_the_checks_on_its_way_say() {
    let m = w::world("ck-cell").await;
    let balance = w::cell("ledger/balance", "account=1200");
    // The first question of all is the one with the checks.
    let r = says(&m, &asking(&balance), "1557", &w::of_1200(), "asked first").await;
    let a = w::read_by_core(&m, &r, &cell_json(&m, &at("ledger/balance"), &[("account", "string", "1200")]), None);
    let c = a.checks.expect("core reads the member");
    assert_eq!((c.agreed, c.explained, c.not_agreed, c.not_checked, c.unfinished), (1, 1, 1, 1, false));
    assert_eq!(c.first_not_agreed, [w::third_day()]);
    let plain = m.get(&balance).await;
    assert_eq!(w::without(&r.json), plain, "the answer is the plain one and the checks");
    says(&m, &asking(&balance), "1557", &w::of_1200(), "asked again").await;
    // The first cell of the way is the figure itself.
    for (day, value, want) in [
        (D1, "100", agreed(1)),
        (D2, "250", said([0, 1, 0, 0], &[])),
        (D3, "1200", said([0, 0, 1, 0], &[w::third_day()])),
        (D4, "7", said([0, 0, 0, 1], &[])),
    ] {
        let path = w::cell("ledger/movement", &format!("account=1200&day={day}"));
        says(&m, &asking(&path), value, &want, "a day").await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_way_to_write_the_request() {
    let m = w::world("ck-forms").await;
    let (balance, year, both) = (at("ledger/balance"), at("year"), at("both"));
    let hash = fn_hash(&m, &balance);
    let passed = w::PASSED;
    let (of_1200, of_the_year) = (w::of_1200(), w::of_the_year());
    let paths = [
        (format!("/cell/{balance}?account=1200&asof={passed}&dm_checks=1"), "1557", &of_1200),
        (format!("/cell/{balance}?account=1200&fn_hash={hash}&dm_checks=1"), "1557", &of_1200),
        (format!("/cell/{balance}?account=1200&fn_hash={hash}&asof={passed}&dm_checks=1"), "1557", &of_1200),
        (call_asking(&format!(r#"{balance}(account: "1200")"#), None), "1557", &of_1200),
        (call_asking(&format!(r#"{balance}("1200")"#), Some(passed)), "1557", &of_1200),
        (call_asking(&format!(r#"{balance}@{hash}(account: "1200")"#), None), "1557", &of_1200),
        (call_asking(&format!(r#"{}("1200").balance()"#, at("ledger")), None), "1557", &of_1200),
        (asking(&w::cell("year", "account=1200")), "1599", &of_the_year),
        (call_asking(&format!(r#"{year}(account: "1200")"#), None), "1599", &of_the_year),
    ];
    for (path, value, want) in &paths {
        says(&m, path, value, want, "one request, written another way").await;
    }
    // A figure without an argument: the question is the only parameter.
    let want = said([5, 1, 1, 1], &[w::third_day()]);
    for path in [format!("/cell/{both}?dm_checks=1"), call_asking(&format!("{both}()"), None)] {
        says(&m, &path, "1587", &want, "no argument").await;
    }
    // A pinned answer echoes its pin, with the checks as without.
    let r = m.get_any(&paths[1].0).await;
    assert_eq!(r.json["fn_hash"], hash.as_str(), "{}", w::text(&r));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_word_a_status_can_have() {
    let m = w::world("ck-words").await;
    let balances =
        [("1000", "30", agreed(4)), ("2000", "15", said([3, 1, 0, 0], &[])), ("3000", "8", said([0, 0, 0, 4], &[]))];
    for (account, value, want) in &balances {
        let path = w::cell("ledger/balance", &format!("account={account}"));
        says(&m, &asking(&path), value, want, "a balance").await;
    }
    says(&m, &asking(&w::cell("year", "account=1000")), "35", &agreed(5), "two classes, all agreed").await;
    // The rows read directly pass no day: that is no check, and not that all agree.
    says(&m, &asking(&w::cell("ledger/turnover", "account=1200")), "1557", &no_check(), "the short way").await;
    let bank = w::cell("ledger/bank", &format!("account=1200&day={D3}"));
    says(&m, &asking(&bank), "1250", &no_check(), "a recorded figure without a check").await;
    // A recorded figure with a check of its own.
    let call = format!(r#"{}(company: "1200", quarter: 2)"#, at("vat/as_filed"));
    let filed = |q: &str| asking(&w::cell("vat/filed", &format!("company=1200&quarter={q}")));
    says(&m, &filed("1"), "42", &agreed(1), "a recorded figure").await;
    says(&m, &filed("2"), "9", &said([0, 0, 1, 0], std::slice::from_ref(&call)), "a recorded figure").await;
    let bx = asking(&w::cell("vat/box", "company=1200&quarter=2"));
    says(&m, &bx, "10", &said([0, 0, 1, 0], &[call]), "the computed one").await;
    // A check asked for itself is a figure: the movement that it reads has its check, which is this very cell.
    let check = asking(&w::cell("ledger/bank_agrees", &format!("account=1200&day={D3}")));
    says(&m, &check, "not_agreed", &said([0, 0, 1, 0], &[w::third_day()]), "the check itself").await;
}

/// A subclass that corrects the movement: its own check agrees where the parent's does not, and the parent's is not counted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_class_that_corrects_a_movement_answers_for_the_day_it_corrects() {
    let m = w::world("ck-sub").await;
    let day = format!("account=1200&day={D3}");
    says(&m, &asking(&w::cell("tax_ledger/movement", &day)), "1250", &agreed(1), "corrected").await;
    let parent = asking(&w::cell("ledger/movement", &day));
    says(&m, &parent, "1200", &said([0, 0, 1, 0], &[w::third_day()]), "the parent's").await;
    let balance = asking(&w::cell("tax_ledger/balance", "account=1200"));
    says(&m, &balance, "1607", &said([2, 1, 0, 1], &[]), "the balance over it").await;
    says(&m, &parent, "1200", &said([0, 0, 1, 0], &[w::third_day()]), "the parent's, after it").await;
}

/// The checks are worked out from the two sources, again whenever one of them changes; as of before they say what they said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_checks_follow_the_two_sources() {
    let m = w::world("ck-follow").await;
    let balance = w::cell("ledger/balance", "account=1200");
    says(&m, &asking(&balance), "1557", &w::of_1200(), "before").await;
    // Another statement, and the explanation of the second day fits no more. The figure does not move.
    let (t1, t2) = ("2026-11-15T12:00:02.000000Z", "2026-11-15T12:00:04.000000Z");
    w::feed(&m, &[w::bank(w::PFX, "1200", D2, "180"), w::bank(w::PFX, "1200", D4, "7")], t1);
    let second = w::day_call(w::PFX, "ledger/bank_agrees", "1200", D2);
    let want = said([2, 0, 2, 0], &[second, w::third_day()]);
    says(&m, &asking(&balance), "1557", &want, "the statements changed").await;
    // The other difference is explained, and the third day is mended.
    w::feed(&m, &[w::noted(w::PFX, "1200", D2, "70"), w::row(w::PFX, "1200", D3, "2", "50")], t2);
    says(&m, &asking(&balance), "1607", &said([3, 1, 0, 0], &[]), "mended").await;
    for (asof, value, want) in [
        ("2026-11-15T12:00:01.000000Z", "1557", &w::of_1200()),
        ("2026-11-15T12:00:03.000000Z", "1557", &want),
        (w::PASSED, "1607", &said([3, 1, 0, 0], &[])),
    ] {
        says(&m, &asking(&format!("{balance}&asof={asof}")), value, want, "as of then").await;
    }
}

// ---- 3. without the question -------------------------------------------------------------------------------------------------------

/// What was asked, the status, the headers a cache reads, and the bytes.
type Answers = Vec<(String, u16, Vec<String>, Vec<u8>)>;

/// Every answer that is asked for without the checks.
async fn plain_answers(m: &Served) -> Answers {
    let passed = w::PASSED;
    let mut paths = Vec::new();
    for account in ["1200", "1000", "3000"] {
        for f in ["ledger/balance", "ledger/turnover", "gated"] {
            paths.push(w::cell(f, &format!("account={account}")));
            paths.push(w::cell(f, &format!("account={account}&asof={passed}")));
        }
    }
    paths.push(w::cell("year", "account=1200"));
    paths.push(w::call(&format!("{}()", at("both"))));
    paths.push(w::cell("tax_ledger/balance", "account=1200"));
    for day in [D3, D4] {
        for f in ["ledger/movement", "ledger/bank", "ledger/bank_agrees"] {
            paths.push(w::cell(f, &format!("account=1200&day={day}")));
        }
    }
    for f in ["ledger/movement", "ledger/bank", "ledger/bank_agrees"] {
        for more in ["", "&format=csv"] {
            paths.push(w::slice(f, &format!("account=1200&day=*&asof={passed}{more}")));
        }
    }
    let mut out = Vec::new();
    for path in paths {
        let (r, h) = w::get_as(m, &path, None).await;
        let head = |k: &str| format!("{k}: {:?}", h.get(k));
        out.push((path, r.status, ["cache-control", "link", "vary", "etag"].map(head).to_vec(), r.body));
    }
    let balance = format!(r#"{}(account: "1200")"#, at("ledger/balance"));
    let row = format!(r#"{}(account: "1200", day: {D3}, n: 1)"#, at("ledger/row"));
    let overrides = json!([{"cell": row, "value": {"type": "number", "value": "1250"}}]);
    let bodies = [
        ("/cells", json!([balance, format!("{}?account=1200", at("gated")), format!("{}(", at("year"))])),
        ("/whatif", json!({"cell": balance, "overrides": overrides})),
        ("/whatif", json!({"cells": [balance, format!(r#"{}(account: "1200")"#, at("year"))], "overrides": overrides})),
        ("/x/calc", json!({"formula": format!("{balance} * 2")})),
    ];
    for (path, body) in bodies {
        let r = m.post_raw(path, serde_json::to_vec(&body).unwrap()).await;
        out.push((format!("{path} {body}"), r.status, Vec::new(), r.body));
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_the_question_every_answer_is_what_it_is_without_a_check_in_any_class() {
    let bare = w::serve_with(w::books("ck-bytes-bare", false), None, |_| {}).await;
    let want = plain_answers(&bare).await;
    let m = w::world("ck-bytes").await;
    let same = |got: Answers, when: &str| {
        assert_eq!(got.len(), want.len());
        for ((path, status, head, body), (_, status_then, head_then, body_then)) in got.iter().zip(&want) {
            let (body, body_then) = (String::from_utf8_lossy(body), String::from_utf8_lossy(body_then));
            assert!(!body.contains("\"checks\""), "{when}: {path}: {body}");
            assert_eq!(body, body_then, "{when}: {path}");
            assert_eq!((status, head), (status_then, head_then), "{when}: {path}: the status and what a cache reads");
        }
    };
    same(plain_answers(&m).await, "before anybody asked for the checks");
    for path in [w::cell("year", "account=1200"), w::slice("ledger/movement", "account=1200&day=*")] {
        assert_eq!(m.get_any(&asking(&path)).await.status, 200);
    }
    same(plain_answers(&m).await, "after the checks were asked");
    // The same in the other order: a mesh whose first question was the one with the checks.
    let m = w::world("ck-bytes-after").await;
    for account in ["1200", "1000", "3000"] {
        let path = asking(&w::cell("year", &format!("account={account}")));
        assert_eq!(m.get_any(&path).await.status, 200, "{path}");
    }
    same(plain_answers(&m).await, "the checks were asked first");
    // Where no class names a check, the question has its answer too: there is none.
    let path = asking(&w::cell("year", "account=1200"));
    says(&bare, &path, "1599", &no_check(), "books without a check").await;
}

// ---- 4. refused --------------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_value_another_place_or_twice_is_refused_as_any_reserved_name_is() {
    let m = w::world("ck-refused").await;
    let hash = fn_hash(&m, &at("ledger/balance"));
    let slice_hash = fn_hash(&m, &at("ledger/movement"));
    let passed = w::PASSED;
    let ends = |hash: &str| {
        let mut v: Vec<String> = ["0", "2", "01", "true", "yes", "", "*", "1%20", "%31", "1.0"]
            .iter()
            .map(|x| format!("&dm_checks={x}"))
            .collect();
        v.push("&dm_checks=1&dm_checks=1".into());
        v.push("&dm_checks=0&dm_checks=1".into());
        v.push("&dm_checks=1&dm_checks=0".into());
        v.push(format!("&dm_checks=1&asof={passed}"));
        v.push(format!("&dm_checks=1&fn_hash={hash}"));
        v
    };
    let mut paths: Vec<String> =
        ends(&hash).iter().map(|e| format!("{}{e}", w::cell("ledger/balance", "account=1200"))).collect();
    paths.extend(ends(&slice_hash).iter().map(|e| format!("{}{e}", w::slice("ledger/movement", "account=1200&day=*"))));
    paths.push(w::cell("ledger/balance", "dm_checks=1&account=1200"));
    paths.push(w::cell("ledger/movement", &format!("account=1200&dm_checks=1&day={D3}")));
    let mut cases: Vec<(String, &str)> = paths.into_iter().map(|p| (p, "E_CANON_ARG_NAME")).collect();
    // Between the pin and the instant: the pin is no more the last but one, and stands before a name (5.4, step 3), whatever the name is.
    for (base, hash) in [
        (w::cell("ledger/balance", "account=1200"), &hash),
        (w::slice("ledger/movement", "account=1200&day=*"), &slice_hash),
    ] {
        cases.push((format!("{base}&fn_hash={hash}&dm_checks=1&asof={passed}"), "E_CANON_ARG_ORDER"));
    }
    for (path, code) in &cases {
        let r = m.get_any(path).await;
        let other = m.get_any(&path.replace("dm_checks", "dm_others")).await;
        assert_eq!((r.status, r.json["outcome"].as_str()), (400, Some("bad_request")), "{path}: {}", w::text(&r));
        assert_eq!(r.json["error"], *code, "{path}: {}", w::text(&r));
        assert_eq!(r.json, other.json, "{path}: as any dm_ name");
    }
    // After a call, and what is no parameter of any request.
    let call = w::call(&format!(r#"{}(account: "1200")"#, at("ledger/balance")));
    let after = ["?dm_checks=0", "?dm_checks=", "?dm_checks", "?dm_checks=1&dm_checks=1", "?DM_CHECKS=1", "?checks=1"];
    let mut paths: Vec<String> = after.iter().map(|e| format!("{call}{e}")).collect();
    paths.push(format!("{call}?dm_checks=1&asof={passed}"));
    paths.push(format!("{call}?asof={passed}&dm_checks=0"));
    paths.push(w::cell("ledger/balance", "account=1200&dm_checks"));
    paths.push(w::cell("ledger/balance", "account=1200&checks=1"));
    paths.push(w::cell("ledger/balance", "dm_checks=1"));
    for path in &paths {
        let r = m.get_any(path).await;
        assert_eq!((r.status, r.json["outcome"].as_str()), (400, Some("bad_request")), "{path}: {}", w::text(&r));
        assert!(r.json.get("receipt").is_none() && r.json.get("checks").is_none(), "{path}: {}", w::text(&r));
    }
    says(&m, &asking(&w::cell("ledger/balance", "account=1200")), "1557", &w::of_1200(), "the right one").await;
}

/// A table has no place for the checks of its rows, and an explanation is no figure: the question is refused there, not passed over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_table_and_an_explanation_refuse_the_question() {
    let m = w::world("ck-tables").await;
    for f in ["ledger/movement", "ledger/bank"] {
        for format in ["csv", "arrow"] {
            let path = w::slice(f, &format!("account=1200&day=*&format={format}"));
            assert_eq!(m.raw(&path).await.0, 200, "{path}: the table as ever");
            let r = m.get_any(&asking(&path)).await;
            assert_eq!((r.status, r.json["error"].as_str()), (400, Some("E_PARSE_URI")), "{path}: {}", w::text(&r));
        }
    }
    // Arrow by the header alone.
    let path = asking(&w::slice("ledger/movement", "account=1200&day=*"));
    let sent = m.http.get(format!("{}{path}", m.base)).header("accept", "application/vnd.apache.arrow.stream").send();
    let r = sent.await.unwrap();
    let (status, body) = (r.status().as_u16(), r.bytes().await.unwrap());
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    assert_eq!((status, v["error"].as_str()), (400, Some("E_PARSE_URI")), "{path}, Accept: {v}");
    let path = format!("/explain/{}?account=1200", at("ledger/balance"));
    assert_eq!(m.raw(&path).await.0, 200, "{path}: the explanation as ever");
    let r = m.get_any(&asking(&path)).await;
    assert_eq!((r.status, r.json["error"].as_str()), (400, Some("E_CANON_ARG_NAME")), "{path}: {}", w::text(&r));
}

// ---- 5. an argument named checks ------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_argument_named_checks_is_an_argument() {
    let m = w::world("ck-named").await;
    let named = w::cell("named", "checks=1200");
    let r = m.get(&named).await;
    assert_eq!(r["receipt"]["value"], "1557", "{r}");
    assert!(r.get("checks").is_none(), "the argument asks for nothing: {r}");
    says(&m, &asking(&named), "1557", &w::of_1200(), "the argument and the question").await;
    let call = format!(r#"{}(checks: "1000")"#, at("named"));
    says(&m, &call_asking(&call, None), "30", &agreed(4), "as a call").await;
    let r = batch(&m, &[format!("{}?checks=1200", at("named")), format!("{call}?dm_checks=1")]).await;
    assert!(r.json[0]["envelope"].get("checks").is_none(), "{}", w::text(&r));
    assert_eq!(r.json[1]["envelope"]["checks"], agreed(4), "{}", w::text(&r));
}

// ---- 6. a page ------------------------------------------------------------------------------------------------------------------------

/// The members of the slice at `path`, by their day or quarter, over all its pages: the value and what it says.
async fn pages(m: &Served, path: &str, key: &str) -> (Vec<(String, String, Value)>, usize) {
    let (mut out, mut n) = (Vec::new(), 0);
    let mut next = Some(path.to_string());
    while let Some(path) = next {
        let v = m.get(&path).await;
        n += 1;
        assert!(n < 10, "the pages do not end");
        assert!(v.get("checks").is_none(), "the page has none of its own: {v}");
        for x in v["members"].as_array().unwrap_or_else(|| panic!("no members: {v}")) {
            let of = x["receipt"]["cell"]["args"][key]["value"].as_str().unwrap().to_string();
            out.push((of, x["receipt"]["value"].as_str().unwrap().to_string(), x["checks"].clone()));
        }
        next = v["next"].as_str().map(|u| u.replacen(&format!("https://{HOST}"), "", 1));
    }
    (out, n)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_member_of_a_page_has_its_own_and_so_has_the_next_page() {
    let days: Vec<(String, String, Value)> = vec![
        (D1.into(), "100".into(), agreed(1)),
        (D2.into(), "250".into(), said([0, 1, 0, 0], &[])),
        (D3.into(), "1200".into(), said([0, 0, 1, 0], &[w::third_day()])),
        (D4.into(), "7".into(), said([0, 0, 0, 1], &[])),
    ];
    let second = format!(r#"{}(company: "1200", quarter: 2)"#, at("vat/as_filed"));
    let quarters: Vec<(String, String, Value)> = vec![
        ("1".into(), "42".into(), agreed(1)),
        ("2".into(), "9".into(), said([0, 0, 1, 0], std::slice::from_ref(&second))),
    ];
    for (size, of_days, of_quarters) in [(1000, 1, 1), (1, 4, 2), (3, 2, 1)] {
        let m = w::serve_with(w::books(&format!("ck-page-{size}"), true), None, |c| c.slice_page = size).await;
        let movements = w::slice("ledger/movement", "account=1200&day=*");
        // First with the question: an answer that is kept for the page may not lose it or give it to the other.
        for turn in ["first", "again"] {
            let (got, n) = pages(&m, &asking(&movements), "day").await;
            assert_eq!(got, days, "pages of {size}, {turn}");
            assert!(n >= of_days, "pages of {size}: {n}");
            let (got, n) = pages(&m, &asking(&w::slice("vat/filed", "company=1200&quarter=*")), "quarter").await;
            assert_eq!(got, quarters, "recorded figures, pages of {size}, {turn}");
            assert!(n >= of_quarters, "pages of {size}: {n}");
            let (plain, _) = pages(&m, &movements, "day").await;
            assert!(plain.iter().all(|(_, _, c)| c.is_null()), "not asked, {turn}: {plain:?}");
            let (none, _) = pages(&m, &asking(&w::slice("ledger/bank", "account=1200&day=*")), "day").await;
            assert_eq!(none.len(), 3);
            assert!(none.iter().all(|(_, _, c)| *c == no_check()), "recorded, without a check: {none:?}");
        }
        let past = format!("{movements}&asof={}", w::PASSED);
        assert_eq!(pages(&m, &asking(&past), "day").await.0, days, "as of an instant, pages of {size}");
        assert_eq!(pages(&m, &past, "day").await.0.len(), 4);
    }
}

/// The page as a client that asked reads it, and the page with what it left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn core_reads_the_page_and_a_page_of_checks_that_have_no_word() {
    let m = w::world("ck-page-core").await;
    let r = m.get_any(&asking(&w::slice("ledger/movement", "account=1200&day=*"))).await;
    let slice = slice_json(&m, &at("ledger/movement"), &[("account", "string", "1200")], &["day"]);
    let req = datumesh_core::SliceRequest::new(&core_slice_id(&slice), None).unwrap().with_checks();
    datumesh_core::check_slice_answer(r.status, &r.body, &keys(&m.lite), &req)
        .unwrap_or_else(|e| panic!("{e}: {}", w::text(&r)));
    // The check of the fourth day has no value: it is left out of the page of the checks, as without the question.
    let checks = w::slice("ledger/bank_agrees", "account=1200&day=*");
    let (plain, asked) = (m.get(&checks).await, m.get(&asking(&checks)).await);
    assert_eq!(asked["left_out"], plain["left_out"], "{asked}");
    assert_eq!(asked["members"].as_array().unwrap().len(), 3, "{asked}");
}

// ---- 7. a batch -------------------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn in_a_batch_each_request_asks_for_itself() {
    let m = w::world("ck-batch").await;
    let (balance, year) = (at("ledger/balance"), at("year"));
    let items = [
        format!("{balance}?account=1200&dm_checks=1"),
        format!("{balance}?account=1200"),
        format!(r#"{year}(account: "1200")?dm_checks=1"#),
        format!(r#"{year}(account: "1200")"#),
        format!("{balance}?account=1000&asof={}&dm_checks=1", w::PASSED),
        format!("{balance}?account=1200&dm_checks=0"),
        format!("{balance}?account=1200&dm_checks=1"),
        format!("{}?account=1200&dm_checks=1", at("gated")),
        format!("{}?account=1200&dm_checks=1", at("ledger/turnover")),
    ];
    for turn in ["first", "again"] {
        let r = batch(&m, &items).await;
        assert_eq!(r.status, 200, "{}", w::text(&r));
        let got = r.json.as_array().unwrap();
        assert_eq!(got.len(), items.len());
        let want = [
            Some(w::of_1200()),
            None,
            Some(w::of_the_year()),
            None,
            Some(agreed(4)),
            None,
            Some(w::of_1200()),
            None,
            Some(no_check()),
        ];
        for (i, want) in want.iter().enumerate() {
            assert_eq!(got[i]["envelope"].get("checks"), want.as_ref(), "{turn}: item {i}: {}", got[i]);
        }
        assert_eq!(got[5]["status"], 400, "{turn}: another value than 1: {}", got[5]);
        assert_eq!(got[5]["envelope"]["error"], "E_CANON_ARG_NAME", "{turn}: {}", got[5]);
        assert_eq!((&got[7]["status"], &got[7]["envelope"]["outcome"]), (&json!(404), &json!("not_covered")), "{turn}");
        assert_eq!(w::without(&got[0]["envelope"]), got[1]["envelope"], "{turn}: the plain one and the checks");
        // Each is the answer of its request alone.
        for (i, item) in items.iter().enumerate().filter(|(_, item)| !item.contains('(')) {
            assert_eq!(got[i]["envelope"], m.get_any(&format!("/cell/{item}")).await.json, "{turn}: item {i}");
        }
        // The items that did not ask have the bytes that they have alone.
        let alone = m.get_any(&format!("/cell/{}", items[1])).await;
        assert!(w::text(&r).contains(&w::text(&alone)), "{turn}: {}", w::text(&r));
    }
}

// ---- 8. no figure, no checks ----------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_figure_without_a_value_has_no_checks() {
    let m = w::world("ck-none").await;
    let paths = [
        // No statement on the fourth day; a stop; a check without a value; a name that is not bound; a cell that needs its stop.
        w::cell("ledger/bank", &format!("account=1200&day={D4}")),
        w::cell("gated", "account=1200"),
        w::cell("ledger/bank_agrees", &format!("account=1200&day={D4}")),
        w::cell("nothing", "account=1200"),
        w::cell("ledger/balance", "account=1200&asof=2026-11-15T11:00:00.000000Z"),
    ];
    for path in &paths {
        let (plain, asked) = (m.get_any(path).await, m.get_any(&asking(path)).await);
        assert_eq!(plain.status, 404, "the premise: {path}: {}", w::text(&plain));
        assert_eq!((asked.status, &asked.json), (plain.status, &plain.json), "{path}: the same, and no checks");
        assert!(!w::text(&asked).contains("\"checks\""), "{path}: {}", w::text(&asked));
    }
    let stop = m.get_any(&asking(&paths[1])).await;
    assert_eq!(stop.json["stop"]["text"], w::TOO_HIGH, "{}", w::text(&stop));
    // The same formula where it does not stop.
    says(&m, &asking(&w::cell("gated", "account=1000")), "30", &agreed(4), "it does not stop").await;
}
