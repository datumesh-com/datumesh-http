//! http 0.6.4: the mesh's answers for a listed name match spec-0.7.1 (5.5, 16.8, D126, D127). Written before the fix; the
//! implementer never edits them.
//!
//! The answers are checked as a strict client of spec-0.7.1 checks them: by datumesh-core 0.3.15, whose branch spec-0.7.1
//! (0e90c28) carries that revision's describe, find-result and envelope checks. Core 0.3.15 is not yet on crates.io, so it
//! is the dev-dependency `datumesh-core-071` (a git dependency, tests only: the library still builds on core 0.3.14, and
//! cargo drops a dev-dependency without a version when it packages the crate). At core 0.3.15's release it becomes a
//! crates.io dev-dependency.
//!
//! The world is the listing tests' (`common/listing060.rs`): the listing mesh lists `source.example/bank_rate` from the
//! source mesh `source.example` through `DATUMESH_PEERS`.
//!
//! * describe of a listed name (and `/fn/<name>?format=json`, which gives describe's members) is a function answer (16.8):
//!   `args` and `returns` (the source's descriptor's), `listed`, `mesh`, `publisher`, `last_seen`; no `descriptor`, which
//!   belongs to class answers (a strict client refuses it with `E_DESCRIBE`). **Fails on 0.6.3:** the answer carries
//!   `descriptor` and lacks `args` and `returns`.
//! * a listed find result passes the find-result check (9.6, 16.8): it names its function `fn` (with `publisher`, the host
//!   of `fn`; `invalid/describe-find-result-listed-no-fn`), with `listed`, `mesh` and `last_seen`. **Fails on 0.6.3:** the
//!   result carries `name` and `publisher` but no `fn`, so the check refuses `publisher` ("publisher is given with fn").
//! * `E_LISTED_ELSEWHERE` at `/cell` (a cell and a call), the slice endpoint, a batch item, versions, `/x/versions` and
//!   `/x/calc`: 404 `not_covered` with exactly `mesh` = `https://source.example` (D126) and `name`, the listed name. **Passes
//!   on 0.6.3** (it pins that shape; CONTRACT-spec-0.7.1 "Decided 2 Dec" item 1).
//! * ("Decided 3 Dec: http 0.6.4") every find result, held or listed, names `fn` (equal to `name`) and passes the
//!   find-result check, `source` aside (items 1, 2); describe of a listed name has no `outcome` (item 3); with no day last
//!   seen in the host's row, `last_seen` is the day listed (item 4). **Fail on 0.6.3:** no `fn`; `outcome` is there;
//!   `last_seen` is `""`. An empty listing description (item 4) cannot be stored (the store and both schemas require 1 to
//!   1024 bytes), so no test makes one.

#[path = "common/catjob.rs"]
mod catjob;
#[path = "common/catworld.rs"]
mod catworld;
mod common;
#[path = "common/crworld.rs"]
mod crworld;
#[path = "common/listing060.rs"]
mod listing060;

use std::collections::BTreeMap;

use catworld::*;
use common::readpath::*;
use common::world::call_path;
use datumesh_core_071 as core071;
use datumesh_store::{ListedHost, Store};
use listing060::*;
use serde_json::{json, Value};

const D: &str = "2026-03-02";

async fn get_json(m: &Served, path: &str) -> (u16, Vec<u8>, Value) {
    let (status, body) = m.raw(path).await;
    let v = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, body, v)
}

async fn post_json(m: &Served, path: &str, body: Vec<u8>) -> (u16, Vec<u8>, Value) {
    let r = m
        .http
        .post(format!("{}{path}", m.base))
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await
        .unwrap();
    let status = r.status().as_u16();
    let b = r.bytes().await.unwrap().to_vec();
    let v = serde_json::from_slice(&b).unwrap_or(Value::Null);
    (status, b, v)
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// The source's descriptor of `bank_rate`, as the source mesh serves it: the function a client holds.
async fn held(src: &Source, hash: &str) -> (Vec<u8>, core071::FunctionDescriptor) {
    let (status, bytes) = src.mesh.raw(&format!("/descriptor/{hash}")).await;
    assert_eq!(status, 200, "the source serves its descriptor: {}", text(&bytes));
    let d = core071::FunctionDescriptor::from_json(&bytes).unwrap_or_else(|e| panic!("{e}: {}", text(&bytes)));
    (bytes, d)
}

/// describe of a listed name is a spec-0.7.1 function answer (16.8, D127): `args` and `returns` are the descriptor's (all
/// of its arguments), the four listed members go together, and no member of another kind (`descriptor`, a class
/// answer's) is in it. `/fn/<name>?format=json` gives describe's members, so it passes the same check.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn describe_of_a_listed_name_is_a_spec_0_7_1_function_answer() {
    let w = listed_world("p064-describe").await;
    let hash = src_hash(&w.src, &bank_rate());
    let (m, src) = serve_listed(w, &[]).await;
    let (bytes, fd) = held(&src, &hash).await;
    let sig = serde_json::from_slice::<Value>(&bytes).unwrap()["signature"].clone();
    for path in [format!("/describe/{}", bank_rate()), format!("/fn/{}?format=json", bank_rate())] {
        let (status, body, v) = get_json(&m, &path).await;
        let t = text(&body);
        assert_eq!(status, 200, "{path}: {t}");
        assert_eq!(v["kind"], "function", "{path}: {t}");
        assert_eq!(v["fn"], bank_rate(), "{path}: {t}");
        assert!(v.get("descriptor").is_none(), "{path}: `descriptor` is a class answer's member (16.8): {t}");
        assert!(v.get("outcome").is_none(), "{path}: `outcome` is an envelope's member, not a describe answer's: {t}");
        assert_eq!(v["args"], sig["args"], "{path}: args are the descriptor's arguments, all of them: {t}");
        assert_eq!(v["returns"], sig["returns"], "{path}: returns is the descriptor's: {t}");
        // the strict check of spec-0.7.1, against the held descriptor (steps 2, 3 and 6)
        let got = core071::check_describe_with(&body, &BTreeMap::new(), std::slice::from_ref(&fd))
            .unwrap_or_else(|e| panic!("{path}: a spec-0.7.1 client refuses the answer: {e}: {t}"));
        assert_eq!(got.kind, core071::DescribeKind::Function, "{path}");
        assert_eq!(got.function.as_deref(), Some(bank_rate().as_str()), "{path}");
        assert_eq!(got.fn_hash.as_deref(), Some(hash.as_str()), "{path}");
        assert!(got.listed, "{path}: listed: {t}");
        assert_eq!(got.mesh.as_deref(), Some(SRC_ORIGIN), "{path}: mesh is https://<host of fn> (D126)");
        assert_eq!(got.publisher.as_deref(), Some(SRC), "{path}: publisher is the host of fn");
        assert_eq!(got.last_seen.as_deref(), Some(DAY1), "{path}: last_seen is the day the source was last reached");
    }
}

/// A listed find result passes spec-0.7.1's find-result check (9.6, 16.8, D127): it names its function `fn`, so that
/// `publisher` and `mesh` can be checked against its host (`invalid/describe-find-result-listed-no-fn`), and carries
/// `listed`, `mesh`, `publisher` and `last_seen` together.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listed_find_result_passes_the_spec_0_7_1_find_result_check() {
    let w = listed_world("p064-find").await;
    let (m, _src) = serve_listed(w, &[]).await;
    // the listed result's place in its subject is read from the catalogue's last build (as l5_find_... waits for it)
    assert_eq!(until_built(&m, "/catalog").await.status, 200);
    let v = m.find("bank rate").await;
    let r = result(&v, &bank_rate());
    assert_eq!(r["fn"], bank_rate(), "a listed result names its function, fn: {r}");
    assert_eq!(r["publisher"], SRC, "{r}");
    let body = serde_json::to_vec(r).unwrap();
    let got = core071::check_find_result(&body)
        .unwrap_or_else(|e| panic!("a spec-0.7.1 client refuses the listed find result: {e}: {r}"));
    assert!(got.listed, "{r}");
    assert_eq!(got.mesh.as_deref(), Some(SRC_ORIGIN), "{r}");
    assert_eq!(got.publisher.as_deref(), Some(SRC), "{r}");
    assert_eq!(got.last_seen.as_deref(), Some(DAY1), "{r}");
}

/// The members of `E_LISTED_ELSEWHERE` (5.5, D126): `not_covered`, 404, `error`, and `mesh` and `name`, both required; no
/// other member (a `not_covered` may also carry `fn_hash`, `resolved` and `shadows`, which a listed read has no use for:
/// they are not asserted absent).
#[track_caller]
fn assert_listed_envelope(status: u16, v: &Value, body: &str, what: &str) {
    assert_eq!(status, 404, "{what}: {body}");
    let Some(m) = v.as_object() else { panic!("{what}: an object: {body}") };
    for k in m.keys() {
        assert!(
            ["outcome", "error", "mesh", "name", "fn_hash", "resolved", "shadows"].contains(&k.as_str()),
            "{what}: {k} is not a member of a not_covered envelope (5.5): {body}"
        );
    }
    assert_eq!(v["outcome"], "not_covered", "{what}: {body}");
    assert_eq!(v["error"], "E_LISTED_ELSEWHERE", "{what}: {body}");
    assert_eq!(v["mesh"], SRC_ORIGIN, "{what}: mesh is exactly https://<host of name> (D126): {body}");
    assert_eq!(v["name"], bank_rate(), "{what}: name is the listed name: {body}");
}

/// `E_LISTED_ELSEWHERE` at every read of a listed name has the spec-0.7.1 shape: `/cell` (a cell, the same as of an
/// instant, and a call, 5.8) and the slice endpoint as core 0.3.15 checks them (`check_answer`, `check_slice_answer`), a
/// batch item (`check_batch`, 5.7), and versions, `/x/versions` and `/x/calc` by the members of 5.5.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e_listed_elsewhere_has_the_spec_0_7_1_shape_at_every_read() {
    let w = listed_world("p064-envelope").await;
    let hash = src_hash(&w.src, &bank_rate());
    let (m, _src) = serve_listed(w, &[]).await;
    let l = bank_rate();
    let (ns, f) = l.rsplit_once('/').unwrap();
    let cell = |arg: core071::Arg| core071::Cell {
        ns: ns.into(),
        fn_name: f.into(),
        fn_hash: hash.clone(),
        args: [("date".to_string(), arg)].into_iter().collect(),
    };
    let date = core071::Scalar::from_lexical(core071::Type::Date, D).unwrap();
    let cell_id = cell(core071::Arg::Value(date)).id();
    let slice_id = cell(core071::Arg::Slice).id();
    let keys = core071::Keys::new();
    let listed = |a: &core071::Answer, what: &str| {
        assert_eq!(a.outcome, core071::AnswerOutcome::NotCovered, "{what}");
        assert_eq!(a.error, Some(core071::ErrorCode::ListedElsewhere), "{what}");
        assert_eq!(a.mesh(), Some(SRC_ORIGIN), "{what}");
        assert_eq!(a.name(), Some(l.as_str()), "{what}");
    };

    // /cell: the cell now, as of an instant, and the call form
    for (path, asof) in [
        (format!("/cell/{l}?date={D}"), None),
        (format!("/cell/{l}?date={D}&asof={MESH_NOW}"), Some(MESH_NOW)),
        (format!("/cell/{}", call_path(&format!("{l}(date: {D})"))), None),
    ] {
        let (status, body, v) = get_json(&m, &path).await;
        assert_listed_envelope(status, &v, &text(&body), &path);
        let req = core071::Request::new(&cell_id, asof).unwrap();
        let a = core071::check_answer(status, &body, &keys, &req)
            .unwrap_or_else(|e| panic!("{path}: a spec-0.7.1 client refuses it: {e}: {}", text(&body)));
        listed(&a, &path);
    }

    // the slice endpoint (5.6)
    let path = format!("/slice/{l}?date=*");
    let (status, body, v) = get_json(&m, &path).await;
    assert_listed_envelope(status, &v, &text(&body), &path);
    let req = core071::SliceRequest::new(&slice_id, None).unwrap();
    let a = core071::check_slice_answer(status, &body, &keys, &req)
        .unwrap_or_else(|e| panic!("{path}: a spec-0.7.1 client refuses it: {e}: {}", text(&body)));
    listed(&a, &path);

    // a batch item (5.7)
    let (status, body, v) =
        post_json(&m, "/cells", serde_json::to_vec(&json!([format!("{l}(date: {D})")])).unwrap()).await;
    assert_eq!(status, 200, "{}", text(&body));
    let item = &v[0];
    assert_listed_envelope(
        item["status"].as_u64().unwrap_or(0) as u16,
        &item["envelope"],
        &text(&body),
        "POST /cells item",
    );
    let req = core071::Request::new(&cell_id, None).unwrap();
    let b = core071::check_batch(status, &body, &keys, std::slice::from_ref(&req))
        .unwrap_or_else(|e| panic!("POST /cells: a spec-0.7.1 client refuses it: {e}: {}", text(&body)));
    let core071::Batch::Items(items) = b else { panic!("POST /cells: items, not a refusal: {}", text(&body)) };
    assert_eq!(items.len(), 1, "{}", text(&body));
    let a = items[0]
        .as_ref()
        .unwrap_or_else(|e| panic!("POST /cells item: a spec-0.7.1 client refuses it: {e}: {}", text(&body)));
    listed(a, "POST /cells item");

    // versions (9.8) and the mesh's own routes
    for path in [format!("/versions/{l}?date={D}"), format!("/x/versions/{l}?date={D}")] {
        let (status, body, v) = get_json(&m, &path).await;
        assert_listed_envelope(status, &v, &text(&body), &path);
    }
    for formula in [format!("{l}(date: {D}) * 2"), format!("sum({l}(date: *))")] {
        let (status, body, v) =
            post_json(&m, "/x/calc", serde_json::to_vec(&json!({ "formula": formula })).unwrap()).await;
        assert_listed_envelope(status, &v, &text(&body), &format!("/x/calc {formula}"));
    }
}

/// Every find result passes core 0.3.15's find-result check (9.6, 16.8; "Decided 3 Dec: http 0.6.4" item 1): a result
/// carries `publisher`, so it names `fn` (equal to `name`, which stays), the name whose host `publisher` is. Held results
/// as well as listed ones, in a query's answer and in the empty query's listing. `source` (object or string) is left to the
/// next spec round (item 2), so it is taken out before the check.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_find_result_held_or_listed_passes_the_find_result_check() {
    let w = listed_world("p064-find-held").await;
    let (m, _src) = serve_listed(w, &[]).await;
    assert_eq!(until_built(&m, "/catalog").await.status, 200);
    let check_all = |v: &Value, what: &str| -> usize {
        let mut held = 0;
        for r in results(v) {
            assert_eq!(r["fn"], r["name"], "{what}: a result names fn, equal to name: {r}");
            let mut c = r.clone();
            if let Some(o) = c.as_object_mut() {
                o.remove("source");
            }
            core071::check_find_result(&serde_json::to_vec(&c).unwrap())
                .unwrap_or_else(|e| panic!("{what}: a spec-0.7.1 client refuses the result: {e}: {r}"));
            if r.get("listed").is_none() {
                held += 1;
            }
        }
        held
    };
    let v = m.find("bank rate").await;
    assert!(check_all(&v, "find bank rate") >= 1, "the relay, a held result, is among them: {:?}", names(&v));
    // the empty query's listing comes from the find thread's build: wait for it
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let listing = loop {
        let (status, body) = m.raw("/find?q=").await;
        if status == 200 {
            break serde_json::from_slice::<Value>(&body).unwrap();
        }
        assert!(std::time::Instant::now() < deadline, "the empty query is answered within 30 s: {status}");
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    };
    assert!(check_all(&listing, "the empty query") >= 1, "{listing}");
}

/// When the host's row has no day last seen, a listed answer's `last_seen` is the day the name was listed (a date, 3.2),
/// never `""` ("Decided 3 Dec: http 0.6.4" item 4): in describe and in a find result.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn last_seen_falls_back_to_the_day_listed() {
    let w = listed_world("p064-last-seen").await;
    let store = &w.lite.store;
    store.put_listed_host(&ListedHost { host: SRC.into(), last_seen: None, unreachable_since: None }).unwrap();
    assert_eq!(store.listed_host(SRC).unwrap().expect("the host's row").last_seen, None, "the row has no last_seen");
    let listed_at = store.listing(&bank_rate()).unwrap().expect("the listing").listed_at;
    let day = listed_at[..10].to_string();
    let (m, _src) = serve_listed(w, &[]).await;
    let (status, body, v) = get_json(&m, &format!("/describe/{}", bank_rate())).await;
    let t = text(&body);
    assert_eq!(status, 200, "{t}");
    assert_eq!(v["last_seen"], day.as_str(), "describe: last_seen is the day listed ({listed_at}): {t}");
    assert_eq!(until_built(&m, "/catalog").await.status, 200);
    let f = m.find("bank rate").await;
    let r = result(&f, &bank_rate());
    assert_eq!(r["last_seen"], day.as_str(), "find: last_seen is the day listed ({listed_at}): {r}");
}
