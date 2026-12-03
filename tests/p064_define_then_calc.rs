//! Item 5 of 2 Dec (CONTRACT-item5-rate-limited-reads.md, "http, define then calc on one mesh"): a
//! define made on a mesh is never absent to a calc on the same mesh asked at once.
//!
//! The define is `POST /bundles` (the HTTP surface that binds a function and its data). Each of 20
//! rounds, with no sleep anywhere, defines a fresh function (the stored `<host>/b4/level(site)` with
//! one receipt, value `42 + i`) and then at once asks:
//!
//! * `GET /cell/<host>/b4/level?site=N`: `ok`, the receipt's value `42 + i`;
//! * `POST /x/calc` of `<host>/b4/level(site: "N") * 2`: HTTP 200, `value` `2 * (42 + i)`.
//!
//! The rounds use 20 publisher hosts (`d0.example` .. `d19.example`, stub meshes reached through the
//! peers), because `POST /bundles` admits 10 bundles an hour per host; 20 bundles stay under the mesh's
//! 60 an hour, and 60 requests under the per-IP burst of 120 (the mesh's default limits are kept).
//!
//! A regression guard: one mesh commits the define before it answers it, so this passes on 0.6.3.

#[path = "common/calculus.rs"]
mod calculus;
mod common;
#[path = "common/publish4.rs"]
mod publish4;

use publish4::*;
use serde_json::{json, Value};

const ROUNDS: usize = 20;

fn host(i: usize) -> String {
    format!("d{i}.example")
}

/// The members of a calc answer, at the top level or under `calculation`.
fn ans(v: &Value) -> &Value {
    v.get("calculation").unwrap_or(v)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_define_is_answered_at_once_by_cell_and_calc_twenty_times() {
    let mut stubs = Vec::new();
    for i in 0..ROUNDS {
        stubs.push(Stub::start(&host(i)).await);
    }
    let peers: Vec<(String, String)> = stubs.iter().map(Stub::peer).collect();
    let p = public("p064-define-calc", &peers, Some("*")).await;
    for i in 0..ROUNDS {
        let h = host(i);
        let value = (42 + i).to_string();
        let bundle = simple_bundle_with(&h, &common::seed_for(&h), vec![level_receipt(&h, "N", &value, TX)], None);
        let r = p.post(bundle).await;
        assert_eq!(r.status, 201, "round {i}: the define: {}", r.text());
        assert_eq!(r.json()["names"], json!([level_name(&h)]), "round {i}");

        // At once: the cell of the function just defined.
        let c = p.get(&level_cell_path(&h, "N"), &[]).await;
        assert_eq!(c.status, 200, "round {i}: /cell right after the define: {}", c.text());
        let cj = c.json();
        assert_eq!(
            (cj["outcome"].as_str(), cj["receipt"]["value"].as_str()),
            (Some("ok"), Some(value.as_str())),
            "round {i}: {cj}"
        );

        // At once: a calc over it.
        let formula = format!(r#"{}(site: "N") * 2"#, level_name(&h));
        let res =
            p.m.http
                .post(format!("{}/x/calc", p.m.base))
                .header("content-type", "application/json")
                .body(serde_json::to_vec(&json!({ "formula": formula })).unwrap())
                .send()
                .await
                .unwrap();
        let status = res.status().as_u16();
        let body = res.bytes().await.unwrap();
        let text = String::from_utf8_lossy(&body).into_owned();
        assert_eq!(status, 200, "round {i}: /x/calc right after the define: {text}");
        let v: Value = serde_json::from_slice(&body).unwrap_or_else(|e| panic!("round {i}: not JSON ({e}): {text}"));
        assert_eq!(
            ans(&v)["value"].as_str(),
            Some((2 * (42 + i)).to_string().as_str()),
            "round {i}: the calc's value: {text}"
        );
    }
}
