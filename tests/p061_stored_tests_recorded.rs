//! http 0.6.1, CONTRACT-patch-0.6.1 item 2b (the user's order of 30 Nov, item 2): a stored function's tests
//! that a publish reruns read the cells it wrote. Written first; FAIL until then.
//!
//! Found on production (30 Nov): since the guard patch (store 0.6.5, G9), a version is recorded at the greater
//! of its tx and the store's recording clock, and a read as of A finds only versions recorded at or before A.
//! `publish-stored` and a bundle rerun the stored function's tests at the publish's own clock reading (`now`,
//! the cells' tx), which is before the versions' recorded time. So every test of a cell the publish wrote
//! answered `error: … is not stored at <now>`, an open counterexample, while the cell itself answers its value.
//! All 14 par_yield tests of the data of 27 Nov on production are such false counterexamples.
//!
//! The rule: the tests a publish reruns run at an instant at or after every version the publish recorded,
//! and their `last_run_at` is that instant. And the operator command `datumesh-mesh rerun-tests <function>`
//! reruns every held test of a stored function now, writing a row only when its result changed; its last
//! stdout line is one JSON object with `changed`.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;

use common::lite::{HOST, NOW};
use common::pub031::{function_line, rate_cell, rate_sig};
use common::*;
use datumesh_store::pg_unstable::postgres::{Config as PgConfig, NoTls};
use datumesh_store::{PgStore, PoolOptions, Store};

const F: &str = "mesh-test.datumesh.com/scratch_1_7a/par_like";
const CALL: &str = r#"mesh-test.datumesh.com/scratch_1_7a/par_like(base: "EUR", quote: "USD", date: 2026-03-02)"#;
const KEY_FROM: &str = "2026-01-01T00:00:00.000000Z";

fn test_line(value: &str) -> String {
    format!(r#"{{"call":{},"expect":{{"type":"number","value":"{value}"}},"test":"{F}"}}"#, serde_json::json!(CALL))
}

/// The function, its one cell (no `tx`: the publish's clock) and one test of that cell.
fn lines() -> Vec<String> {
    vec![function_line(F, &rate_sig(), None), rate_cell(F, "1.0832", None, None, None), test_line("1.0832")]
}

struct Fx {
    db: TestDb,
    dir: PathBuf,
    key_file: PathBuf,
    file: PathBuf,
}

impl Fx {
    fn new(what: &str) -> Fx {
        let db = TestDb::migrated();
        let key = key_for(HOST);
        let doc = datumesh_http::keydoc::with_key(HOST, None, &key, KEY_FROM).unwrap();
        bl(|| db.store(2).put_namespace(HOST, &doc, KEY_FROM).unwrap());
        let dir = std::env::temp_dir().join(format!("p061-stored-tests-{what}-{}-{}", std::process::id(), db.name));
        std::fs::create_dir_all(&dir).unwrap();
        let key_file = dir.join("mesh.key");
        std::fs::write(&key_file, format!("{}\n", datumesh_core::lexical::to_hex(&seed_for(HOST)))).unwrap();
        std::fs::set_permissions(&key_file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let file = dir.join("feed.jsonl");
        std::fs::write(&file, lines().iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        Fx { db, dir, key_file, file }
    }

    fn mesh(&self, args: &[&str]) -> std::process::Output {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_datumesh-mesh"))
            .args(args)
            .env("DATABASE_URL", self.db.url())
            .env("DATUMESH_HOST", HOST)
            .env("DATUMESH_KEY_FILE", &self.key_file)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "datumesh-mesh {args:?}: {} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    fn rows(&self) -> Vec<datumesh_store::FunctionTest> {
        bl(|| {
            let s = self.db.store(2);
            let hash = s.resolve_binding(F, END).unwrap().expect("bound").fn_hash;
            s.function_tests(&hash).unwrap()
        })
    }

    fn sql(&self, q: &str) {
        let cfg: PgConfig = self.db.url().parse().unwrap();
        let q = q.to_string();
        bl(move || cfg.connect(NoTls).unwrap().batch_execute(&q).unwrap());
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const END: &str = "9999-12-31T23:59:59.999999Z";

/// The production path: `datumesh-mesh publish-stored` (the system clock, the store's recording clock). The test
/// of the cell the file wrote passes, and it ran at or after the version's recorded time.
#[test]
fn a_publish_stored_reruns_its_tests_after_the_versions_it_recorded() {
    let fx = Fx::new("cli");
    fx.mesh(&["publish-stored", fx.file.to_str().unwrap()]);
    let rows = fx.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let r = &rows[0];
    assert_eq!(
        r.last_result.as_deref(),
        Some("pass"),
        "a stored cell the publish wrote is a false counterexample: {r:?}"
    );
    let recorded = bl(|| fx.db.store(2).versions_of_function_for_test(F));
    let at = r.last_run_at.clone().expect("the test ran");
    assert!(at >= recorded, "the test ran at {at}, before the version was recorded at {recorded}");
}

/// The library path on a store whose recording clock is a millisecond after the publish's clock (as on
/// production, where the store reads its clock after the publish read its own): the test still passes.
#[test]
fn a_publish_on_a_store_that_records_later_reruns_its_tests_after_the_record() {
    let db = TestDb::migrated();
    let key = key_for(HOST);
    let later = plus(NOW, 1_000);
    let clock: datumesh_store::RecordingClock = Arc::new(move || later.clone());
    let store: PgStore =
        PgStore::connect_with(&db.url(), PoolOptions::new().max_size(4).recording_clock(clock)).unwrap();
    let doc = datumesh_http::keydoc::with_key(HOST, None, &key, KEY_FROM).unwrap();
    bl(|| store.put_namespace(HOST, &doc, KEY_FROM).unwrap());
    let dir = std::env::temp_dir().join(format!("p061-stored-tests-lib-{}-{}", std::process::id(), db.name));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("feed.jsonl");
    std::fs::write(&file, lines().iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    let owned = vec![HOST.to_string()];
    bl(|| datumesh_http::publish::publish_stored_with(&store, &key, HOST, &owned, &file, &common::pub031::opts(NOW)))
        .unwrap_or_else(|e| panic!("{e}"));
    let hash = bl(|| store.resolve_binding(F, END)).unwrap().unwrap().fn_hash;
    let rows = bl(|| store.function_tests(&hash)).unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].last_result.as_deref(), Some("pass"), "{rows:?}");
    assert!(rows[0].last_run_at.as_deref().unwrap_or("") >= plus(NOW, 1_000).as_str(), "{rows:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The repair: a row left `error` by the bug (as production's 14) is brought back by
/// `datumesh-mesh rerun-tests <function>`; a second run changes nothing.
#[test]
fn rerun_tests_repairs_a_false_counterexample_and_then_changes_nothing() {
    let fx = Fx::new("repair");
    fx.mesh(&["publish-stored", fx.file.to_str().unwrap()]);
    // The state the bug left on production, made as the store keeps it: the row and its function's counts
    // (function_test_counts is kept by the store in the transaction of each write, not by a trigger).
    fx.sql(&format!(
        "UPDATE function_tests SET last_result = 'error', last_detail = '{CALL} is not stored at {NOW}' \
         WHERE last_result = 'pass'; \
         UPDATE function_test_counts SET error = error + pass, pass = 0 WHERE pass > 0",
        CALL = CALL.replace('\'', "''")
    ));
    assert_eq!(fx.rows()[0].last_result.as_deref(), Some("error"));
    let out = fx.mesh(&["rerun-tests", F]);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let first: serde_json::Value =
        serde_json::from_str(stdout.lines().last().unwrap_or("")).unwrap_or_else(|e| panic!("{e}: {stdout}"));
    assert_eq!(first["changed"], serde_json::json!(1), "{stdout}");
    assert_eq!(fx.rows()[0].last_result.as_deref(), Some("pass"), "{:?}", fx.rows());
    let out = fx.mesh(&["rerun-tests", F]);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let second: serde_json::Value =
        serde_json::from_str(stdout.lines().last().unwrap_or("")).unwrap_or_else(|e| panic!("{e}: {stdout}"));
    assert_eq!(second["changed"], serde_json::json!(0), "{stdout}");
}

/// `rerun-tests` of a name that is not bound fails, and names it.
#[test]
fn rerun_tests_of_an_unbound_name_fails() {
    let fx = Fx::new("unbound");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_datumesh-mesh"))
        .args(["rerun-tests", "mesh-test.datumesh.com/scratch_1_7a/nothing"])
        .env("DATABASE_URL", fx.db.url())
        .env("DATUMESH_HOST", HOST)
        .env("DATUMESH_KEY_FILE", &fx.key_file)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("nothing"), "{}", String::from_utf8_lossy(&out.stderr));
}

/// The version's recorded time of the one cell of `F` (the latest of its versions).
trait RecordedOf {
    fn versions_of_function_for_test(&self, f: &str) -> String;
}

impl RecordedOf for PgStore {
    fn versions_of_function_for_test(&self, f: &str) -> String {
        let hash = self.resolve_binding(f, END).unwrap().unwrap().fn_hash;
        let cell = datumesh_core::Cell {
            ns: "mesh-test.datumesh.com/scratch_1_7a".into(),
            fn_name: "par_like".into(),
            fn_hash: hash,
            args: args(&[("base", s("EUR")), ("date", d("2026-03-02")), ("quote", s("USD"))]),
        };
        self.latest(&cell.id()).unwrap().expect("the cell is stored").recorded
    }
}
