//! `POST /whatif` with `cells` (tests first; the test writer's; branch what-if-many; provisional). Text: datumesh-spec-many SPEC.md 5.9,
//! "Several cells under one set of overrides". Not compiled or run when written.
//!
//! 1. `cells` with three calls: 200, an array in order, each item exactly {envelope, request, status}; `request` is the text as sent;
//!    each envelope is byte for byte what `/whatif` with that `cell` and the same asof answers (compared with `asof` given).
//! 2. Without `asof` all scenarios state one asof.
//! 3. One item that faults, one name not bound, one text that does not parse, one restricted by policy: its own envelope and status,
//!    the others right.
//! 4. Refused whole, one envelope: `cell` and `cells` together, `cells` with `solve`, `cells` that is no array or holds a
//!    non-string (E_SCHEMA), 65 cells (E_CANON_LIMIT), a bad override (its code), empty overrides (E_SCHEMA), no cell (E_SCHEMA).
//! 5. No cells: 400, `bad_request` with E_SCHEMA, one envelope.  6. The rate limit: n cells cost n.  7. Nothing stored: `/cell` afterwards gives the real figure, no new
//!    receipt or version.  8. The body with `cell` answers as before.

#[path = "common/calculus.rs"]
mod calculus;
mod common;

use calculus::*;
use common::pub031::snapshot;
use common::readpath::*;
use serde_json::{json, Value};

async fn mesh(label: &str) -> Served {
    serve_lite(label, &whatif_lines(&calc()), None, |_| {}).await
}

fn call(c: &Calc, f: &str, args: &str) -> String {
    format!(
        "{}({args})",
        match f {
            "double" => &c.double,
            "inverse" => &c.inverse,
            "square" => &c.square,
            "all_sum" => &c.all_sum,
            "reading" => &c.reading,
            _ => panic!(),
        }
    )
}

fn reading(c: &Calc, m: &Served, site: &str) -> Value {
    cell_json(m, &c.reading, &[("site", "string", site)])
}

/// The envelope of each item and the whole array's raw text.
fn items(r: &Reply) -> &Vec<Value> {
    r.json.as_array().unwrap_or_else(|| panic!("an array: {}", String::from_utf8_lossy(&r.body)))
}

fn text_of(r: &Reply) -> String {
    String::from_utf8(r.body.clone()).unwrap()
}

/// 1. Three calls, in order, each item exactly {envelope, request, status}; each envelope is byte for byte what `/whatif` gives.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_calls_give_an_array_in_order_each_as_whatif_gives_it() {
    let c = calc();
    let m = mesh("wc-three").await;
    let ov = canonical_overrides(&[(reading(&c, &m, "N"), "100")]);
    let texts =
        [call(&c, "double", "site: \"N\""), call(&c, "reading", "site: \"N\""), call(&c, "all_sum", "scale: 1")];
    let r = m.whatif(&json!({"cells": texts, "asof": MESH_NOW, "overrides": ov})).await;
    assert_eq!(r.status, 200, "{}", text_of(&r));
    let got = items(&r);
    assert_eq!(got.len(), 3);
    for (i, text) in texts.iter().enumerate() {
        let item = got[i].as_object().expect("an object");
        let mut keys: Vec<&str> = item.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["envelope", "request", "status"], "item {i}");
        assert_eq!(item["request"], json!(text), "the text as sent");
        let single = m.whatif(&json!({"cell": text, "asof": MESH_NOW, "overrides": ov})).await;
        assert_eq!(item["status"], json!(single.status), "item {i}");
        assert_eq!(item["envelope"], single.json, "item {i}: the same envelope");
        assert!(text_of(&r).contains(&text_of(&single)), "item {i}: byte for byte what /whatif answers");
    }
    assert_eq!(got[0]["envelope"]["scenario"]["value"], "200");
    assert_eq!(got[1]["envelope"]["scenario"]["value"], "100");
}

/// 2. Without `asof` all scenarios state one asof (the mesh's now).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_asof_all_scenarios_state_one_asof() {
    let c = calc();
    let m = mesh("wc-asof").await;
    let ov = canonical_overrides(&[(reading(&c, &m, "N"), "100")]);
    let texts =
        [call(&c, "double", "site: \"N\""), call(&c, "reading", "site: \"S\""), call(&c, "all_sum", "scale: 1")];
    let r = m.whatif(&json!({"cells": texts, "overrides": ov})).await;
    assert_eq!(r.status, 200, "{}", text_of(&r));
    let asofs: Vec<&Value> = items(&r).iter().map(|i| &i["envelope"]["scenario"]["asof"]).collect();
    assert!(asofs.iter().all(|a| **a == *asofs[0] && a.is_string()), "{asofs:?}");
    assert_eq!(*asofs[0], json!(MESH_NOW));
}

/// 3. One item that faults, one name not bound, one text that does not parse, one restricted by policy: each its own envelope and
///    status (that `/whatif` gives for it alone); the others right.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_that_fails_has_its_own_envelope_and_the_others_are_right() {
    let c = calc();
    let policy = format!(r#"{{"{}":{{"principals":["alice"]}}}}"#, c.square);
    let m = serve_lite("wc-items", &whatif_lines(&c), None, |cfg| {
        cfg.policy = datumesh_http::config::Policy::from_json(policy.as_bytes()).unwrap();
    })
    .await;
    // inverse = 1 / reading: overriding reading(N) to 0 faults it.
    let ov = canonical_overrides(&[(reading(&c, &m, "N"), "0")]);
    let unbound = format!("{}/not_bound(site: \"N\")", c.double.rsplit_once('/').unwrap().0);
    let texts = vec![
        call(&c, "double", "site: \"N\""),
        call(&c, "inverse", "site: \"N\""),
        unbound,
        "not a call".to_string(),
        call(&c, "square", "site: \"N\""),
        call(&c, "reading", "site: \"S\""),
    ];
    let r = m.whatif(&json!({"cells": texts, "asof": MESH_NOW, "overrides": ov})).await;
    assert_eq!(r.status, 200, "{}", text_of(&r));
    let got = items(&r);
    assert_eq!(got.len(), texts.len());
    for (i, text) in texts.iter().enumerate() {
        let single = m.whatif(&json!({"cell": text, "asof": MESH_NOW, "overrides": ov})).await;
        assert_eq!(got[i]["status"], json!(single.status), "item {i}: {text}");
        assert_eq!(got[i]["envelope"], single.json, "item {i}: {text}");
        assert_eq!(got[i]["request"], json!(text));
    }
    let outcome =
        |i: usize| (got[i]["status"].as_u64().unwrap(), got[i]["envelope"]["outcome"].as_str().unwrap().to_string());
    assert_eq!(outcome(0), (200, "scenario".into()), "the first is right");
    assert_eq!(outcome(1), (404, "not_covered".into()), "a fault");
    assert_eq!(got[1]["envelope"]["fault"], "E_FORMULA_DIV_ZERO");
    assert_eq!(outcome(2), (404, "not_covered".into()), "a name not bound");
    assert_eq!(got[2]["envelope"]["error"].as_str().or(got[2]["envelope"]["fault"].as_str()), Some("E_NAME_UNBOUND"));
    assert_eq!(outcome(3), (400, "bad_request".into()), "a text that does not parse");
    assert_ne!(outcome(4).1, "scenario", "restricted by policy: not a scenario: {}", got[4]);
    assert_eq!(outcome(5), (200, "scenario".into()), "the last is right");
}

/// 4. Refused whole, one envelope.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bad_body_is_refused_whole_with_one_envelope() {
    let c = calc();
    let m = mesh("wc-bad").await;
    let t0 = call(&c, "double", "site: \"N\"");
    let ok_ov = json!([{"cell": call(&c, "reading", "site: \"N\""), "value": {"type": "number", "value": "1"}}]);
    let many: Vec<String> = (0..65).map(|_| t0.clone()).collect();
    let q = |site: &str| call(&c, "reading", &format!("site: \"{site}\""));
    let cases: Vec<(&str, Value, &str)> = vec![
        ("cell and cells together", json!({"cell": t0, "cells": [t0], "overrides": ok_ov}), "E_SCHEMA"),
        (
            "cells with solve",
            json!({"cells": [t0], "overrides": [], "solve": {"vary": q("N"), "target": t0, "equals": "50", "lo": "0", "hi": "100"}}),
            "E_SCHEMA",
        ),
        ("cells that is no array", json!({"cells": t0, "overrides": ok_ov}), "E_SCHEMA"),
        ("cells with a non-string", json!({"cells": [t0, 5], "overrides": ok_ov}), "E_SCHEMA"),
        ("65 cells", json!({"cells": many, "overrides": ok_ov}), "E_CANON_LIMIT"),
        (
            "a bad override",
            json!({"cells": [t0], "overrides": [{"cell": q("N"), "value": {"type": "string", "value": "x"}}]}),
            "E_CANON_TYPE",
        ),
        ("empty overrides", json!({"cells": [t0], "overrides": []}), "E_SCHEMA"),
    ];
    for (what, body, code) in cases {
        let r = m.whatif(&body).await;
        assert_eq!(r.status, 400, "{what}: {}", text_of(&r));
        assert!(r.json.is_object(), "{what}: one envelope, not an array: {}", text_of(&r));
        assert_eq!(
            (r.json["outcome"].as_str(), r.json["error"].as_str()),
            (Some("bad_request"), Some(code)),
            "{what}: {}",
            r.json
        );
    }
}

/// 5. No cells: a malformed request, 400 `bad_request` with `E_SCHEMA`, one envelope.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_cells_is_a_400_with_e_schema() {
    let c = calc();
    let m = mesh("wc-none").await;
    let ov = canonical_overrides(&[(reading(&c, &m, "N"), "1")]);
    let r = m.whatif(&json!({"cells": [], "overrides": ov})).await;
    assert_eq!(r.status, 400, "{}", text_of(&r));
    assert_eq!(
        (r.json["outcome"].as_str(), r.json["error"].as_str()),
        (Some("bad_request"), Some("E_SCHEMA")),
        "{}",
        r.json
    );
}

/// 6. The rate limit: n cells cost n.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rate_limit_charges_each_cell() {
    let c = calc();
    let m = serve_lite("wc-rate", &whatif_lines(&c), None, |cfg| {
        cfg.rate.per_ip = 1;
        cfg.rate.ip_burst = 10;
    })
    .await;
    let ov = canonical_overrides(&[(reading(&c, &m, "N"), "1")]);
    let t0 = call(&c, "double", "site: \"N\"");
    let six: Vec<String> = (0..6).map(|_| t0.clone()).collect();
    let r = m.whatif(&json!({"cells": six, "overrides": ov})).await;
    assert_eq!(r.status, 200, "six cells cost six of the ten: {}", text_of(&r));
    let r = m.whatif(&json!({"cells": six, "overrides": ov})).await;
    assert_eq!(
        (r.status, r.json["outcome"].as_str()),
        (429, Some("rate_limited")),
        "six more need six, four are left: {}",
        text_of(&r)
    );
    let r = m.whatif(&json!({"cell": t0, "overrides": ov})).await;
    assert_eq!(r.status, 200, "one cell costs one: {}", text_of(&r));
}

/// 7. Nothing stored: `/cell` afterwards gives the real figure, and no receipt or version is added.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_stored() {
    let c = calc();
    let m = mesh("wc-store").await;
    let before = snapshot(&m.lite);
    let real_before = m.get(&format!("/cell/{}?site=N", c.double)).await;
    let ov = canonical_overrides(&[(reading(&c, &m, "N"), "100")]);
    let texts = [call(&c, "double", "site: \"N\""), call(&c, "all_sum", "scale: 1")];
    let r = m.whatif(&json!({"cells": texts, "overrides": ov})).await;
    assert_eq!(r.status, 200, "{}", text_of(&r));
    let after_get = m.get(&format!("/cell/{}?site=N", c.double)).await;
    assert_eq!(after_get["receipt"]["value"], real_before["receipt"]["value"], "the real figure, not the scenario's");
    assert!(after_get.get("scenario").is_none(), "{after_get}");
    // The read itself may store the computed version it makes; the scenario's request stored nothing of its own: take the
    // snapshot after the second real read and compare with a third.
    let mid = snapshot(&m.lite);
    let _ = m.whatif(&json!({"cells": texts, "overrides": ov})).await;
    assert_eq!(snapshot(&m.lite), mid, "a request with cells writes nothing");
    let _ = before;
}

/// 8. The body with `cell` answers as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_body_with_cell_answers_as_before() {
    let c = calc();
    let m = mesh("wc-one").await;
    let ov = canonical_overrides(&[(reading(&c, &m, "N"), "100")]);
    let r = m.whatif(&json!({"cell": call(&c, "double", "site: \"N\""), "overrides": ov})).await;
    assert_eq!(r.status, 200, "{}", text_of(&r));
    assert_eq!(scenario_value(&r), "200");
    assert!(r.json.is_object() && r.json.get("scenario").is_some(), "one envelope, as before: {}", r.json);
}
