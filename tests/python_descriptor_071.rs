//! datumesh-http 0.7.1, item 8 (the test writer's, written before the code): a build WITHOUT core's `python` feature
//! reads a stored Python function. PLAN-071-python-cell-read.md; the local peers are datumesh-local's
//! `python_cell_read_071*.rs`.
//!
//! In 0.7.0 `Inner::descriptor` parses the stored bytes with `FunctionDescriptor::from_json`, which refuses `lang:
//! python` without the feature, so `Inner::binding` and `Inner::pinned` fail and every cell of such a function is
//! answered `E_FN_UNAVAILABLE`; `Client::descriptor` and `Client::slice_from` parse the same way.
//!
//! What must hold in 0.7.1 (feature off; the fixture is built by hand: the descriptors are what a Python publisher
//! writes, hashed by JCS + sha256, the receipt is signed by the mesh's test key; the value was not computed here):
//! * (a) a mesh whose store holds a Python descriptor (put by `Store::put_descriptor_hashed`, store 0.8.2), its
//!   binding, a receipt and a version answers the cell `ok` with the stored value and the receipt.
//! * (b) a cell of it with no stored version is `not_covered` (never computed, never a crash).
//! * (c) the function's page (`/fn/<name>`) and `describe` do not fail.
//! * (d) `Client::descriptor` fetches the descriptor from such a mesh (hash checked) and returns its bytes.
//! * (e) a tampered descriptor served is refused by the client with `E_FN_HASH_MISMATCH`.
//! * (f) the mesh code never calls `put_descriptor_hashed` (a mesh does not take foreign descriptors by that way).
//!
//! No new item of the library's API is named. Needs the store's `put_descriptor_hashed` to COMPILE (a temporary
//! `[patch.crates-io]` to the store 0.8.2 worktree until it is released).

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::lite::*;
use common::receipt_json;
use datumesh_core::json::{self, Value};
use datumesh_core::{sha256_hex, Args, Cell, Receipt, ReceiptBuilder, Scalar, Type};
use datumesh_http::client::{Client, ClientConfig};
use datumesh_http::{Config, Mesh};
use datumesh_store::Store;

const NAME: &str = "mesh-test.datumesh.com/pyleaf";
const SANDBOX: &str = "sha256:8ef324df54fce56ccc53f49e99481917a2634f579856b4004f24c49dc6ceb79c";
const SIG: &str = r#"{"args": {"customer": {"type": "string", "valid": false}}, "order": ["customer"], "returns": {"type": "number", "unit": "1"}}"#;
const BOUND: &str = "2026-10-01T00:00:00.000000Z";
const T_PY: &str = "2026-10-02T16:00:00.000000Z";
const BODY: &str =
    "from decimal import Decimal\n\n\ndef f():\n    return [{\"customer\": \"C1\", \"value\": Decimal(42)}]\n";

fn descriptor_bytes(body: &str) -> Vec<u8> {
    let text = format!(
        r#"{{"code": {{"body": {}, "lang": "python", "sandbox_checksum": "{SANDBOX}"}}, "inputs": [], "signature": {SIG}}}"#,
        String::from_utf8(Value::String(body.into()).to_jcs()).unwrap()
    );
    json::parse(text.as_bytes()).unwrap().to_jcs()
}

struct World {
    lite: Lite,
    descriptor: Vec<u8>,
    hash: String,
    receipt: Vec<u8>,
    receipt_hash: String,
}

fn world(label: &str) -> World {
    let lite = Lite::new(label);
    let descriptor = descriptor_bytes(BODY);
    let hash = sha256_hex(&descriptor);
    let s = &lite.store;
    // The store takes it by the hash check alone; a wrong hash is refused and holds nothing.
    assert!(s.put_descriptor_hashed(&descriptor, &"0".repeat(64)).is_err());
    assert_eq!(s.put_descriptor_hashed(&descriptor, &hash).unwrap(), hash);
    s.bind_name(NAME, &hash, BOUND).unwrap();
    let cell = Cell { ns: HOST.into(), fn_name: "pyleaf".into(), fn_hash: hash.clone(), args: customer("C1") };
    let r = ReceiptBuilder::new()
        .cell(cell.clone())
        .value(Scalar::from_lexical(Type::Number, "42").unwrap())
        .valid(Args::new())
        .asof(T_PY)
        .tx(T_PY)
        .issued(T_PY)
        .publisher(HOST)
        .signer_host(HOST)
        .licence("CC-BY-4.0")
        .summary("A cell of a Python function (test data).")
        .sign(&lite.key)
        .unwrap();
    let receipt = receipt_json(&r);
    let receipt_hash = s.put_receipt(&receipt).unwrap();
    assert_eq!(receipt_hash, r.hash());
    s.put_version(&cell.id(), T_PY, &receipt_hash).unwrap();
    World { lite, descriptor, hash, receipt, receipt_hash }
}

fn customer(v: &str) -> Args {
    let mut a = Args::new();
    a.insert("customer".into(), datumesh_core::Arg::Value(Scalar::from_lexical(Type::String, v).unwrap()));
    a
}

fn mesh(w: &World) -> Mesh {
    let shared: Arc<dyn Store + Send + Sync> = w.lite.store.clone();
    Mesh::builder(Config::new(HOST), shared)
        .signing_key(w.lite.key.clone())
        .clock(Arc::new(FixedClock(NOW)))
        .build()
        .unwrap()
}

struct Served {
    base: String,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Drop for Served {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
    }
}

async fn serve_router(router: axum::Router) -> Served {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>())
            .with_graceful_shutdown(async move {
                let _ = rx.await;
            })
            .await;
    });
    Served { base, stop: Some(tx) }
}

async fn serve(m: &Mesh) -> Served {
    serve_router(m.router()).await
}

async fn get(base: &str, path: &str) -> (u16, Vec<u8>, Option<String>) {
    let r = reqwest::Client::builder().no_proxy().build().unwrap().get(format!("{base}{path}")).send().await.unwrap();
    let status = r.status().as_u16();
    let link = r.headers().get("link").and_then(|v| v.to_str().ok()).map(str::to_string);
    (status, r.bytes().await.unwrap().to_vec(), link)
}

fn outcome(body: &[u8]) -> (String, Value) {
    let env = json::parse(body).unwrap_or_else(|e| panic!("not JSON ({e}): {}", String::from_utf8_lossy(body)));
    (env.get("outcome").and_then(Value::as_str).unwrap_or("").to_string(), env)
}

/// (a) The stored cell is answered from the store, with its receipt.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stored_cell_of_a_python_function_is_answered() {
    let w = world("py071-a");
    let m = mesh(&w);
    let reply = m.cell(&format!("{NAME}?customer=C1"), None);
    let (o, env) = outcome(&reply.body);
    assert_eq!(o, "ok", "{}", String::from_utf8_lossy(&reply.body));
    let rec = env.get("receipt").unwrap();
    assert_eq!(rec.get("value").and_then(Value::as_str), Some("42"), "{}", String::from_utf8_lossy(&reply.body));
    let got = Receipt::from_json(&rec.to_jcs()).unwrap();
    assert_eq!(got.hash(), w.receipt_hash);
    assert_eq!(got.hash(), Receipt::from_json(&w.receipt).unwrap().hash());
    assert_eq!(env.get("fn_hash").and_then(Value::as_str), Some(w.hash.as_str()));

    // Over HTTP as well, and the receipt by its hash.
    let s = serve(&m).await;
    let (status, body, _) = get(&s.base, &format!("/cell/{NAME}?customer=C1")).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    assert_eq!(outcome(&body).0, "ok");
}

/// (b) A cell with no stored version is not covered: not computed, not a crash, not an error.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cell_with_no_version_is_not_covered() {
    let w = world("py071-b");
    let m = mesh(&w);
    let reply = m.cell(&format!("{NAME}?customer=C2"), None);
    let (o, _) = outcome(&reply.body);
    assert_eq!(o, "not_covered", "{}", String::from_utf8_lossy(&reply.body));
    // Nothing was computed and stored.
    let id = Cell { ns: HOST.into(), fn_name: "pyleaf".into(), fn_hash: w.hash.clone(), args: customer("C2") }.id();
    assert!(w.lite.store.latest(&id).unwrap().is_none());
}

/// (c) The function's page and `describe` do not fail.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_page_and_describe_do_not_fail() {
    let w = world("py071-c");
    let m = mesh(&w);
    let s = serve(&m).await;
    let (status, body, _) = get(&s.base, &format!("/fn/{NAME}")).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let (status, body, link) = get(&s.base, &format!("/describe/{}", common::world::call_path(NAME))).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    assert_eq!(link, Some(format!("<https://{HOST}/fn/{NAME}>; rel=\"describedby\"")));
    // The descriptor itself is served by its hash (the stored bytes, unchanged).
    let (status, body, _) = get(&s.base, &format!("/descriptor/{}", w.hash)).await;
    assert_eq!(status, 200);
    assert_eq!(body, w.descriptor);
}

fn client_for(base: &str) -> Client {
    let mut cfg = ClientConfig::default();
    cfg.peers.insert(HOST.into(), base.into());
    cfg.timeout = Duration::from_secs(5);
    Client::new(cfg)
}

/// (d) The client's descriptor fetch accepts the Python descriptor whose hash matches and gives its bytes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_client_fetches_a_python_descriptor() {
    let w = world("py071-d");
    let m = mesh(&w);
    let s = serve(&m).await;
    let client = client_for(&s.base);
    let hash = w.hash.clone();
    let got = tokio::task::spawn_blocking(move || client.descriptor(HOST, &hash)).await.unwrap();
    let got = got.unwrap_or_else(|e| panic!("{}: {}", e.code.as_str(), e));
    assert_eq!(got, w.descriptor);
    assert_eq!(sha256_hex(&got), w.hash);
}

/// (e) A descriptor served under a hash it does not have is refused with the hash error (not the Python refusal).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tampered_python_descriptor_is_refused() {
    use axum::extract::State;
    use axum::http::{header, StatusCode, Uri};
    use axum::response::IntoResponse;

    let w = world("py071-e");
    let m = mesh(&w);
    let real = serve(&m).await;
    // A proxy to the mesh that serves another Python descriptor (the body changed) at `/descriptor/<hash>`.
    let tampered = descriptor_bytes(&BODY.replace("42", "43"));
    assert_ne!(sha256_hex(&tampered), w.hash);
    #[derive(Clone)]
    struct P {
        base: String,
        tampered: Vec<u8>,
    }
    async fn proxy(State(p): State<P>, uri: Uri) -> impl IntoResponse {
        if uri.path().starts_with("/descriptor/") {
            return (StatusCode::OK, [(header::CONTENT_TYPE, "application/json".to_string())], p.tampered.clone());
        }
        let pq = uri.path_and_query().map(|x| x.as_str()).unwrap_or("/");
        let r =
            reqwest::Client::builder().no_proxy().build().unwrap().get(format!("{}{pq}", p.base)).send().await.unwrap();
        let status = StatusCode::from_u16(r.status().as_u16()).unwrap();
        let ct =
            r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("application/json").to_string();
        (status, [(header::CONTENT_TYPE, ct)], r.bytes().await.unwrap().to_vec())
    }
    let router = axum::Router::new().fallback(proxy).with_state(P { base: real.base.clone(), tampered });
    let front = serve_router(router).await;
    let client = client_for(&front.base);
    let hash = w.hash.clone();
    let got = tokio::task::spawn_blocking(move || client.descriptor(HOST, &hash)).await.unwrap();
    match got {
        Ok(b) => panic!("a tampered descriptor was accepted: {}", String::from_utf8_lossy(&b)),
        Err(e) => assert_eq!(e.code.as_str(), "E_FN_HASH_MISMATCH", "{e}"),
    }
}

/// (f) The mesh code never calls `put_descriptor_hashed` (CI check): it is for a reader's own store, not a mesh's.
#[test]
fn the_mesh_never_calls_put_descriptor_hashed() {
    fn walk(dir: &std::path::Path, hits: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, hits);
            } else if p.extension().is_some_and(|x| x == "rs") {
                if std::fs::read_to_string(&p).unwrap().contains("put_descriptor_hashed") {
                    hits.push(p.display().to_string());
                }
            }
        }
    }
    let mut hits = vec![];
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut hits);
    assert!(hits.is_empty(), "put_descriptor_hashed appears in {hits:?}");
}
