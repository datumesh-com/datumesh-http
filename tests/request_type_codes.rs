//! A request whose argument is not canonical for its declared type is `400 bad_request` with the type's own code, at `/cell`
//! and at `/slice`: an integer `1.5` is `E_CANON_INTEGER`, a year `24` `E_CANON_YEAR`, a month `2026-13` `E_CANON_MONTH`
//! (it was `E_EVAL_UNAVAILABLE`; `envelope.rs`, `TYPE_CODES`). The function has the arguments `k` (a string) and `x` (the
//! type); the arguments are in name order in the query (`E_CANON_ARG_ORDER` otherwise).

mod common;

use common::lite::*;
use common::pub031::function_line;
use common::readpath::serve_lite;

const F: &str = "mesh-test.datumesh.com/scratch_tc/f";

fn sig(ty: &str) -> String {
    format!(
        r#"{{"args":{{"k":{{"type":"string","valid":false}},"x":{{"type":"{ty}","valid":false}}}},"order":["k","x"],"returns":"string"}}"#
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_malformed_integer_year_or_month_is_a_bad_request_with_its_code() {
    for (ty, bad, code) in
        [("integer", "1.5", "E_CANON_INTEGER"), ("year", "24", "E_CANON_YEAR"), ("month", "2026-13", "E_CANON_MONTH")]
    {
        let m = serve_lite(&format!("tc-{ty}"), &[function_line(F, &sig(ty), None)], None, |_| {}).await;
        for path in [format!("/cell/{F}?k=a&x={bad}"), format!("/slice/{F}?k=*&x={bad}")] {
            let (status, body) = m.raw(&path).await;
            let text = String::from_utf8_lossy(&body).into_owned();
            let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_else(|e| panic!("{path}: {e}: {text}"));
            assert_eq!(status, 400, "{path}: {text}");
            assert_eq!(
                (v["outcome"].as_str(), v["error"].as_str()),
                (Some("bad_request"), Some(code)),
                "{path}: {text}"
            );
        }
    }
}
