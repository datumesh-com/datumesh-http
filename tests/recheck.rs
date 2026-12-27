//! http, `datumesh-mesh recheck [<function or cell>...] [--sample N | --all] [--seed S] [--seconds T] [--json]` (BRIEF-check-figures.md,
//! cases 1, 2, 4 and 7; track 1, 25 Dec; test writer's; written before the source; names provisional; not compiled or run). For the operator, no
//! route. The binary runs against the database of a `Node` (`DATABASE_URL`, `DATUMESH_HOST`, `DATUMESH_KEY_FILE`); a held figure is spoiled
//! through the store.
//!
//! 1. a good home: `--all` exits 0 and `differences` is empty, also after an input changed and nobody asked again;
//! 2. a figure spoiled by hand (a receipt with a wrong value put in with a good check): exit 1, named, with both values;
//! 4. it writes nothing: every table's rows before and after, also after a difference;
//! 7. `--seconds 0` looks at none; `--sample 0`, `--sample` with `--all` and an unknown word exit 2.
//!
//! The sample (`--sample`) and the figures of the local file's other cases are the local file's; here the operator's command has the same
//! words and the same exit codes.

mod common;

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::Output;

use common::*;
use datumesh_core::json::{self, Value};
use datumesh_core::{Receipt, ReceiptBuilder};
use datumesh_store::Lineage;

const H: &str = "mesh-test.datumesh.com";
const PRICE_SIG: &str =
    r#"{"args":{"item":{"type":"string","valid":false}},"order":["item"],"returns":{"type":"number","unit":"EUR"}}"#;

fn price() -> String {
    format!("{H}/price")
}

fn double() -> String {
    format!("{H}/double")
}

async fn mesh() -> Node {
    let a = Node::start(H, |_| {}).await;
    a.stored(&price(), PRICE_SIG);
    a.formula(&double(), &format!("{H}/price(item: item) * 2"), PRICE_SIG);
    a.formula(&format!("{H}/plus1"), &format!("{H}/double(item: item) + 1"), PRICE_SIG);
    a.formula(&format!("{H}/plus2"), &format!("{H}/plus1(item: item) + 1"), PRICE_SIG);
    for (i, item) in ["bolt", "nut", "screw"].iter().enumerate() {
        a.put_value(&price(), &args(&[("item", s(item))]), n("100"), &plus(T1, i as i64 * 1_000_000));
    }
    a
}

fn key_file(a: &Node) -> PathBuf {
    let path = std::env::temp_dir().join(format!("recheck-{}-{}.key", std::process::id(), a.db.name));
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path).unwrap();
    writeln!(f, "{}", datumesh_core::lexical::to_hex(&seed_for(&a.host))).unwrap();
    path
}

fn run(a: &Node, args: &[&str]) -> (i32, Value, String) {
    let key = key_file(a);
    let mut all = vec!["recheck"];
    all.extend_from_slice(args);
    all.push("--json");
    let out: Output = std::process::Command::new(env!("CARGO_BIN_EXE_datumesh-mesh"))
        .args(&all)
        .env("DATABASE_URL", a.db.url())
        .env("DATUMESH_HOST", &a.host)
        .env("DATUMESH_KEY_FILE", &key)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&key);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let line = stdout.lines().find(|l| l.starts_with('{'));
    let v = line
        .map(|l| json::parse(l.as_bytes()).unwrap_or_else(|e| panic!("not JSON ({e:?}): {l}")))
        .unwrap_or(Value::Null);
    let all_text = format!("{stdout}{}", String::from_utf8_lossy(&out.stderr));
    eprintln!("recheck: {all:?}: exit {:?}: {all_text}", out.status.code());
    (out.status.code().unwrap_or(-1), v, all_text)
}

fn differences(v: &Value) -> Vec<Value> {
    match v.get("differences") {
        Some(Value::Array(a)) => a.clone(),
        other => panic!("no differences list: {other:?}"),
    }
}

async fn ask_all(a: &Node) {
    for item in ["bolt", "nut", "screw"] {
        let r = a.get(&format!("/cell/{H}/double?item={item}")).await;
        assert_eq!(r.outcome(), "ok", "{}", r.text());
    }
}

fn tables(a: &Node) -> Vec<String> {
    use datumesh_store::pg_unstable::postgres::{Config, NoTls};
    bl(|| {
        let config: Config = a.db.url().parse().unwrap();
        let mut c = config.connect(NoTls).unwrap();
        let names: Vec<String> = c
            .query("SELECT tablename FROM pg_tables WHERE schemaname = 'public' ORDER BY 1", &[])
            .unwrap()
            .iter()
            .map(|r| r.get::<_, String>(0))
            .collect();
        names
            .into_iter()
            .map(|t| {
                let n: i64 = c.query_one(&format!("SELECT count(*) FROM \"{t}\""), &[]).unwrap().get(0);
                format!("{t}: {n} rows")
            })
            .collect()
    })
}

/// 1. A good home: exit 0, no difference; also after an input changed and nobody asked again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn c1_a_good_home_has_no_difference() {
    let a = mesh().await;
    ask_all(&a).await;
    let (code, v, text) = run(&a, &["--all"]);
    assert_eq!(code, 0, "{text}");
    assert!(differences(&v).is_empty(), "{text}");
    a.put_value(&price(), &args(&[("item", s("nut"))]), n("250"), &plus(T2, 0));
    let (code, v, text) = run(&a, &["--all"]);
    assert_eq!(code, 0, "after an input changed and nobody asked again: {text}");
    assert!(differences(&v).is_empty(), "{text}");
}

/// 2 and 4. A figure spoiled by hand: exit 1, named with both values; and nothing is written, also after a difference.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn c2_a_spoiled_figure_is_named_and_c4_nothing_is_written() {
    let a = mesh().await;
    // An honest figure shows the receipt's shape; the figure of "extra" is signed with a wrong value and put in with a good check.
    let r = a.get(&format!("/cell/{H}/double?item=bolt")).await;
    let like = Receipt::from_json(&r.json().get("receipt").unwrap().to_jcs()).unwrap();
    let hp = a.put_value(&price(), &args(&[("item", s("extra"))]), n("100"), &plus(T2, 5));
    let price_receipt = bl(|| Receipt::from_json(&a.store.receipt(&hp).unwrap()).unwrap());
    let mut cell = like.cell().clone();
    cell.args.insert("item".to_string(), datumesh_core::Arg::Value(s("extra")));
    let spoiled = ReceiptBuilder::new()
        .cell(cell.clone())
        .value(n("999"))
        .valid(like.valid().clone())
        .asof(price_receipt.asof())
        .tx(price_receipt.tx())
        .issued(price_receipt.issued())
        .publisher(like.publisher())
        .signer_host(like.signer_host())
        .inputs([hp.clone()])
        .licence(like.licence())
        .summary("double(extra).")
        .sign(&a.key)
        .unwrap();
    let fnh = price_receipt.cell().fn_hash.clone();
    let lineage = Lineage {
        fns: vec![fnh.clone()],
        names: vec![price()],
        name_fns: vec![fnh],
        hosts: vec![H.to_string()],
        input_licences: vec![price_receipt.licence().to_string()],
    };
    bl(|| {
        let h = a.store.put_receipt(&receipt_json(&spoiled)).unwrap();
        let horizon = a.store.seq_horizon().unwrap();
        a.store.put_computed_checked(&cell.id(), price_receipt.tx(), &h, &lineage, (horizon, &now())).unwrap();
    });
    // Two figures above it are made from the spoiled one.
    for f in ["plus1", "plus2"] {
        let r = a.get(&format!("/cell/{H}/{f}?item=extra")).await;
        assert_eq!(r.outcome(), "ok", "{}", r.text());
    }
    let before = tables(&a);
    let (code, v, text) = run(&a, &["--all"]);
    assert_eq!(code, 1, "{text}");
    let diffs = differences(&v);
    assert_eq!(diffs.len(), 3, "the spoiled figure and the two above it: {text}");
    let by = |name: &str| {
        diffs
            .iter()
            .find(|d| d.get("cell").and_then(Value::as_str).is_some_and(|c| c.contains(name)))
            .unwrap_or_else(|| panic!("{name} is named: {text}"))
    };
    let spoiled = by("double");
    assert_eq!(spoiled.get("held").and_then(Value::as_str), Some("999"), "{text}");
    assert_eq!(spoiled.get("recalculated").and_then(Value::as_str), Some("200"), "{text}");
    // The figure two above names `starts_at`: the spoiled one.
    let starts_at = by("plus2").get("starts_at").unwrap_or_else(|| panic!("plus2 names `starts_at`: {text}"));
    assert!(starts_at.get("cell").and_then(Value::as_str).is_some_and(|c| c.contains("double")), "{text}");
    assert_eq!(starts_at.get("held").and_then(Value::as_str), Some("999"), "{text}");
    assert_eq!(starts_at.get("recalculated").and_then(Value::as_str), Some("200"), "{text}");
    assert_eq!(tables(&a), before, "nothing written, also after a difference");
}

/// 7. `--seconds 0` looks at none; a wrong call exits 2.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn c7_seconds_zero_and_wrong_calls() {
    let a = mesh().await;
    ask_all(&a).await;
    let (code, v, text) = run(&a, &["--all", "--seconds", "0"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(v.get("looked_at").and_then(Value::as_number_text), Some("0"), "{text}");
    for bad in [vec!["--nonsense"], vec!["--sample", "0"], vec!["--sample", "5", "--all"]] {
        let (code, _, text) = run(&a, &bad);
        assert_eq!(code, 2, "{bad:?}: {text}");
    }
}
