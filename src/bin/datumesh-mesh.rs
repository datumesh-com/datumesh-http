//! `datumesh-mesh`: the Datumesh mesh server and its tools.
//!
//! ```text
//! datumesh-mesh [serve]          serve (configuration from the environment; see the README)
//! datumesh-mesh migrate          apply the store's schema to DATABASE_URL
//! datumesh-mesh keygen --out <file> [--publish] [--valid-from <instant>] [--rotate | --add]
//!                                a new signing key (seed, mode 0600); --publish adds it to the
//!                                key document of DATUMESH_HOST in the store. With an open key
//!                                there (no valid_to, or a later one) it changes nothing and exits
//!                                2 unless told: --rotate ends the open keys at --valid-from
//!                                (default now), --add keeps them open
//! datumesh-mesh declare --fn <name> --licence <licence> [--valid-from <instant>] [--valid-to <instant>]
//!                                a declaration (SPEC 9.2, spec-0.4.3) in the key document of
//!                                DATUMESH_HOST in the store: <name>, a function under that
//!                                host, may be computed over inputs under the restricted
//!                                <licence> (SPEC 8.5); --valid-from defaults to now; idempotent;
//!                                --valid-to alone ends the one entry that lasts beyond it, with the
//!                                --valid-from of an entry that one; an end is moved earlier, never
//!                                later, and entries are never removed; prints what it did and every
//!                                entry; a --valid-from or --valid-to earlier than now is refused
//!                                (rule A, exit 1)
//! datumesh-mesh validate <host> | --all
//!                                domain validation (`datumesh_http::domain`): fetch
//!                                https://<host>/.well-known/datumesh.json (DATUMESH_PEERS maps a
//!                                host to another origin), check it as SPEC 9.2 says and record
//!                                the outcome in the store (a valid document replaces the stored
//!                                one; the second consecutive failure suspends the namespace; the
//!                                next success reinstates it); --all does every namespace in the
//!                                store but the mesh's own. One JSON line per host; exit 1 when
//!                                any host is invalid. The weekly re-check runs `validate --all`
//! datumesh-mesh apikey --principal <id> --keys-file <file> --out <file> [--limit <per minute>]
//!                                a new API key: its hash appended to the keys file, the key
//!                                itself written to --out (mode 0600), never printed
//! datumesh-mesh publish-stored <file.jsonl> [--backfill]
//!                                stored functions, classes and cells signed with the mesh's key
//!                                (DATUMESH_HOST, DATUMESH_KEY_FILE): `datumesh_http::publish`.
//!                                No binding may start before now (rule A); --backfill lifts that
//!                                for a file whose names and namespaces have no bindings yet, and
//!                                needs DATUMESH_BACKFILL_LOG (the operator log, mode 0600, one
//!                                JCS line appended per run that writes)
//! datumesh-mesh import-vectors <dir>
//!                                the spec's vectors' key documents, descriptors, receipts,
//!                                manifests, name bindings and versions into the store; refused
//!                                as a whole when a name it would bind is under DATUMESH_HOST or
//!                                DATUMESH_NAMESPACES (the mesh's own)
//! datumesh-mesh catalog-build    the catalogue job (CONTRACT-classes-round C5): the classes `catalog/subject` and `catalog/facet`
//!                                and their cells, from the facets of the catalogue entries, signed with the mesh's key
//!                                (DATUMESH_HOST, DATUMESH_KEY_FILE), under the licence DATUMESH_LICENCE; the rule as the
//!                                page /catalog/rule. Takes no flag; prints one JCS line `{"cells":N,"subjects":M}`
//!                                (a rerun over an unchanged catalogue has cells 0). The one run that writes under
//!                                <host>/catalog
//! datumesh-mesh rerun-tests <function name>
//!                                reruns every held test of the stored function bound to the name, at the
//!                                clock now (after every version the store has recorded), and writes a row
//!                                only when its result changed; prints one JCS line
//!                                `{"changed":N,"tests":M}`. An unbound name fails (exit 1) and is named
//! datumesh-mesh import-signed <bundle.json>
//!                                a bundle 1 (`datumesh_http::bundle`, docs/bundle-1.md): its
//!                                descriptors, names and receipts, checked and written when every
//!                                check passes; prints the result as one JCS line (exit 1 with the
//!                                refusal on stderr). The owned namespaces are DATUMESH_NAMESPACES
//! datumesh-mesh recheck [<function or cell>...] [--sample <n> | --all] [--seed <s>] [--seconds <t>] [--json]
//!                                whether held figures are what the recorded cells give: each is answered as a request
//!                                would be today, and worked out anew with nothing held read. Writes nothing and asks no
//!                                other mesh; takes serve's environment. Exit 0: all equal; 1: one differs; 2: not done.
//!                                A sample of 100 when neither --sample nor --all is given
//! datumesh-mesh openapi          print the OpenAPI document
//! datumesh-mesh health [url]     exit 0 when GET <url> (default http://127.0.0.1:8080/health,
//!                                or DATUMESH_LISTEN's) answers 200: a container health check
//! ```

use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use datumesh_core::SigningKey;
use datumesh_engine::{Clock, SystemClock};
use datumesh_http::config::read_secret_file;
use datumesh_http::{Config, Mesh};
use datumesh_store::{migrate, PgStore, PoolOptions, Store};

#[cfg(feature = "mimalloc")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("datumesh-mesh: {msg}");
    std::process::exit(1);
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn store(pool: usize) -> PgStore {
    let url = std::env::var("DATABASE_URL").unwrap_or_else(|_| fail("DATABASE_URL is not set"));
    // Every version a store-writing command records at the system clock (guard patch G9): the
    // mesh's own time, whatever the signed time of the receipt.
    let recording: datumesh_store::RecordingClock =
        std::sync::Arc::new(|| datumesh_engine::Clock::now(&datumesh_engine::SystemClock));
    let barrier = datumesh_http::config::barrier_timeout_of(std::env::var("DATUMESH_BARRIER_TIMEOUT_MS").ok())
        .unwrap_or_else(|e| fail(e));
    let mut opts = PoolOptions::new().max_size(pool.max(2)).recording_clock(recording).barrier_timeout(barrier);
    if let Ok(ca) = std::env::var("DATABASE_CA_FILE") {
        let pem = std::fs::read(&ca).unwrap_or_else(|e| fail(format!("{ca}: {e}")));
        opts = opts.tls_root_certificates_pem(&pem).unwrap_or_else(|e| fail(e));
    }
    PgStore::connect_with(&url, opts).unwrap_or_else(|e| fail(format!("connecting to the store: {e}")))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("serve") => serve(),
        Some("migrate") => {
            let s = store(2);
            migrate::apply(&s).unwrap_or_else(|e| fail(e));
            println!("migrated");
        }
        Some("keygen") => keygen(&args),
        Some("validate") => validate(&args),
        Some("declare") => declare(&args),
        Some("recheck") => recheck(&args[1..]),
        Some("publish-stored") => {
            let file = args.get(1).unwrap_or_else(|| fail("publish-stored <file.jsonl> [--backfill]"));
            let host = std::env::var("DATUMESH_HOST").unwrap_or_else(|_| fail("DATUMESH_HOST is not set"));
            let key_file = std::env::var("DATUMESH_KEY_FILE").unwrap_or_else(|_| fail("DATUMESH_KEY_FILE is not set"));
            let key = read_key(&key_file);
            // The mesh's own namespaces (DATUMESH_NAMESPACES): the owners of the classes it defines.
            let owned = Config::from_env().unwrap_or_else(|e| fail(e)).namespaces;
            let backfill = if args.iter().any(|a| a == "--backfill") {
                let log = std::env::var("DATUMESH_BACKFILL_LOG")
                    .unwrap_or_else(|_| fail("--backfill needs DATUMESH_BACKFILL_LOG"));
                Some(PathBuf::from(log))
            } else {
                None
            };
            let opts = datumesh_http::publish::PublishOptions { clock: Arc::new(SystemClock), backfill };
            let s = store(4);
            let t = std::time::Instant::now();
            // THIS BRANCH ONLY (row 22): the probe's books carry no tests; its publish skips the public rule.
            let p = if std::env::var("DATUMESH_PROBE_UNCHECKED").is_ok() {
                datumesh_http::publish::publish_stored_lanes(&s, &key, &host, &owned, std::path::Path::new(file), &opts)
            } else {
                datumesh_http::publish::publish_stored_checked_lanes(&s, &key, &host, &owned, std::path::Path::new(file), &opts)
            }
            .unwrap_or_else(|e| fail(e));
            for w in &p.warnings {
                eprintln!("warning: {w}");
            }
            println!(
                "{{\"blob_bytes\":{},\"blobs\":{},\"cells\":{},\"classes\":{},\"descriptors\":{},\"functions\":{},\"receipts\":{},\"seconds\":{:.1},\"versions\":{}}}",
                p.blob_bytes, p.blobs, p.cells, p.classes, p.descriptors, p.functions, p.receipts, t.elapsed().as_secs_f64(), p.versions
            );
        }
        Some("rerun-tests") => {
            let name = args.get(1).unwrap_or_else(|| fail("rerun-tests <function name>"));
            let s = store(2);
            let (tests, changed) =
                datumesh_http::publish::rerun_tests(&s, name, &SystemClock).unwrap_or_else(|e| fail(e));
            println!(r#"{{"changed":{changed},"tests":{tests}}}"#);
        }
        Some("catalog-build") => {
            let host = std::env::var("DATUMESH_HOST").unwrap_or_else(|_| fail("DATUMESH_HOST is not set"));
            let key_file = std::env::var("DATUMESH_KEY_FILE").unwrap_or_else(|_| fail("DATUMESH_KEY_FILE is not set"));
            let licence = std::env::var("DATUMESH_LICENCE").unwrap_or_else(|_| fail("DATUMESH_LICENCE is not set"));
            let key = read_key(&key_file);
            let s = store(4);
            let opts = datumesh_http::publish::PublishOptions::system();
            let b = datumesh_http::catalog_build::catalog_build_with(&s, &key, &host, &licence, &opts)
                .unwrap_or_else(|e| fail(e));
            println!(r#"{{"cells":{},"subjects":{}}}"#, b.cells, b.subjects);
        }
        Some("import-signed") => {
            let file = args.get(1).unwrap_or_else(|| fail("import-signed <bundle.json>"));
            let host = std::env::var("DATUMESH_HOST").unwrap_or_else(|_| fail("DATUMESH_HOST is not set"));
            let owned = Config::from_env().unwrap_or_else(|e| fail(e)).namespaces;
            let bytes = std::fs::read(file).unwrap_or_else(|e| fail(format!("{file}: {e}")));
            let s = store(2);
            let i = datumesh_http::bundle::import_signed(&s, &host, &owned, &SystemClock, &bytes)
                .unwrap_or_else(|e| fail(e));
            println!("{}", String::from_utf8_lossy(&i.to_jcs()));
        }
        Some("import-vectors") => {
            let dir = args.get(1).unwrap_or_else(|| fail("import-vectors <spec vectors directory>"));
            let s = store(4);
            let host = std::env::var("DATUMESH_HOST").unwrap_or_else(|_| fail("DATUMESH_HOST is not set"));
            let owned = Config::from_env().unwrap_or_else(|e| fail(e)).namespaces;
            let report = datumesh_http::vectors::import_in(&s, std::path::Path::new(dir), &SystemClock.now(), &host, &owned)
                .unwrap_or_else(|e| fail(e));
            println!("{}", String::from_utf8_lossy(&report.to_jcs()));
        }
        Some("apikey") => {
            let principal = arg(&args, "--principal").unwrap_or_else(|| fail("--principal"));
            let keys = arg(&args, "--keys-file").unwrap_or_else(|| fail("--keys-file"));
            let out = arg(&args, "--out").unwrap_or_else(|| fail("--out"));
            let limit = arg(&args, "--limit").map(|l| l.parse::<u32>().unwrap_or_else(|_| fail("--limit: a number")));
            datumesh_http::apikeys::create_key(&PathBuf::from(&keys), &principal, limit, &PathBuf::from(&out))
                .unwrap_or_else(|e| fail(e));
            println!("key for {principal} written to {out}; its hash appended to {keys}");
        }
        Some("health") => {
            let url = args.get(1).cloned().unwrap_or_else(|| {
                let l = std::env::var("DATUMESH_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".into());
                let port = l.rsplit(':').next().unwrap_or("8080").to_string();
                format!("http://127.0.0.1:{port}/health")
            });
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_global(Some(std::time::Duration::from_secs(5)))
                .build()
                .into();
            match agent.get(&url).call() {
                Ok(r) if r.status().as_u16() == 200 => println!("healthy"),
                Ok(r) => fail(format!("{url}: status {}", r.status().as_u16())),
                Err(e) => fail(format!("{url}: {e}")),
            }
        }
        Some("openapi") => {
            println!("{}", datumesh_http::openapi().to_pretty_json().unwrap_or_default());
        }
        Some(other) => fail(format!(
            "unknown command {other} (serve, migrate, keygen, declare, recheck, validate, apikey, publish-stored, rerun-tests, catalog-build, import-signed, import-vectors, openapi, health)"
        )),
    }
}

/// The signing key from a mode-0600 file of its seed (32 bytes, or 64 hex digits).
fn read_key(path: &str) -> SigningKey {
    let bytes = read_secret_file(std::path::Path::new(path)).unwrap_or_else(|e| fail(e));
    let text = String::from_utf8_lossy(&bytes).trim().to_string();
    let seed: Vec<u8> = if bytes.len() == 32 {
        bytes
    } else if text.len() == 64 {
        (0..64).step_by(2).filter_map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
    } else {
        Vec::new()
    };
    let seed: [u8; 32] =
        seed.try_into().unwrap_or_else(|_| fail(format!("{path}: not a seed (32 bytes or 64 hex digits)")));
    SigningKey::from_seed(&seed)
}

/// The keys of a key document open at `from` (no `valid_to`, or one later than `from`), as (id, valid_from).
fn open_keys(doc: &[u8], from: &str) -> Vec<(String, String)> {
    let Ok(v) = datumesh_core::json::parse(doc) else { return Vec::new() };
    let Some(datumesh_core::json::Value::Array(ks)) = v.get("keys") else { return Vec::new() };
    let text = |k: &datumesh_core::json::Value, n: &str| {
        k.get(n).and_then(datumesh_core::json::Value::as_str).map(str::to_string)
    };
    ks.iter()
        .filter_map(|k| {
            if text(k, "valid_to").is_some_and(|t| t.as_str() <= from) {
                return None;
            }
            Some((text(k, "id")?, text(k, "valid_from").unwrap_or_default()))
        })
        .collect()
}

/// `keygen --out <file> [--publish] [--rotate | --add]`. With `--publish` and an open key in the key document, the
/// command changes nothing and exits 2 unless told: `--rotate` ends the open keys at the new key's `valid_from`
/// (the rule of SPEC 9.5), `--add` keeps them open (CONTRACT-patch-0.6.1 item 5). Both is a usage error.
fn keygen(args: &[String]) {
    let out = arg(args, "--out").unwrap_or_else(|| fail("--out"));
    let publish = args.iter().any(|a| a == "--publish");
    let rotate = args.iter().any(|a| a == "--rotate");
    let add = args.iter().any(|a| a == "--add");
    if rotate && add {
        eprintln!("datumesh-mesh: keygen takes --rotate or --add, not both");
        std::process::exit(2);
    }
    if (rotate || add) && !publish {
        eprintln!("datumesh-mesh: --rotate and --add apply to keygen --publish");
        std::process::exit(2);
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).unwrap_or_else(|e| fail(e));
    let key = SigningKey::from_seed(&seed);
    // The key document is worked out before anything is written: a refusal leaves no key file behind.
    let mut published = None;
    if publish {
        let host = std::env::var("DATUMESH_HOST").unwrap_or_else(|_| fail("DATUMESH_HOST is not set"));
        let now = SystemClock.now();
        let from = arg(args, "--valid-from").unwrap_or(now.clone());
        let s = store(2);
        let existing = s.namespace(&host).unwrap_or_else(|e| fail(e)).map(|n| n.keydoc);
        let open = existing.as_deref().map(|d| open_keys(d, &from)).unwrap_or_default();
        if !open.is_empty() && !rotate && !add {
            for (id, valid_from) in &open {
                eprintln!("open key {id} valid_from {valid_from} in the key document of {host}");
            }
            eprintln!(
                "datumesh-mesh: keygen --publish would end the open key(s) at {from}; pass --rotate to end them at the new key's valid_from, or --add to keep them open"
            );
            std::process::exit(2);
        }
        let doc = match existing.as_deref() {
            Some(d) if add => {
                match datumesh_http::keydoc::with_registered(&host, d, &key.public_key(), &from)
                    .unwrap_or_else(|e| fail(e))
                {
                    Some(doc) => doc,
                    None => fail("the new key is already in the key document"),
                }
            }
            _ => datumesh_http::keydoc::with_key(&host, existing.as_deref(), &key, &from).unwrap_or_else(|e| fail(e)),
        };
        published = Some((s, host, now, from, doc));
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&out).unwrap_or_else(|e| fail(format!("{out}: {e}")));
    f.write_all(format!("{}\n", datumesh_core::lexical::to_hex(&seed)).as_bytes()).unwrap_or_else(|e| fail(e));
    println!("key id {} public {}", key.key_id(), datumesh_core::lexical::to_hex(&key.public_key()));
    if let Some((s, host, now, from, doc)) = published {
        s.put_namespace(&host, &doc, &now).unwrap_or_else(|e| fail(e));
        println!("published in the key document of {host} from {from}");
    }
}

/// `recheck` (provisional), for the operator: see [`datumesh_http::recheck`]. Exit 2 when it could not be done,
/// so that 1 always means a figure that differs.
fn recheck(args: &[String]) {
    let (mut options, words, json) = datumesh_http::recheck::parse(args).unwrap_or_else(|e| undone(e));
    let mut config = Config::from_env().unwrap_or_else(|e| undone(e));
    // Nothing is written: no cell of another mesh is fetched, and no test case installed.
    config.cross_mesh = false;
    config.test_cells = false;
    let key_file = std::env::var("DATUMESH_KEY_FILE").unwrap_or_else(|_| undone("DATUMESH_KEY_FILE is not set"));
    let store: Arc<dyn Store + Send + Sync> = Arc::new(store(2));
    let mut b = Mesh::builder(config, store).signing_key_file(&key_file);
    if let Ok(l) = std::env::var("DATUMESH_LICENCE") {
        b = b.licence(l);
    }
    if let Ok(f) = std::env::var("DATUMESH_FUEL") {
        b = b.fuel(f.parse().unwrap_or_else(|_| undone("DATUMESH_FUEL: a number")));
    }
    let mesh = b.build().unwrap_or_else(|e| undone(e));
    let now = SystemClock.now();
    options.name(&mesh, &now, &words).unwrap_or_else(|e| undone(e));
    let report =
        datumesh_http::recheck::check(mesh.engine(), &**mesh.store(), &now, &options).unwrap_or_else(|e| undone(e));
    match json {
        true => println!("{}", String::from_utf8_lossy(&report.to_value().to_jcs())),
        false => print!("{}", report.to_text()),
    }
    std::process::exit(report.code());
}

/// `recheck` could not be done: 2, never 1.
fn undone(msg: impl std::fmt::Display) -> ! {
    eprintln!("datumesh-mesh: recheck: {msg}");
    std::process::exit(2);
}

fn declare(args: &[String]) {
    let name = arg(args, "--fn").unwrap_or_else(|| fail("--fn <function name>"));
    let licence = arg(args, "--licence").unwrap_or_else(|| fail("--licence <licence>"));
    let from = arg(args, "--valid-from");
    let to = arg(args, "--valid-to");
    let host = std::env::var("DATUMESH_HOST").unwrap_or_else(|_| fail("DATUMESH_HOST is not set"));
    let s = store(2);
    let done =
        datumesh_http::keydoc::declare_entry(&s, &host, &name, &licence, from.as_deref(), to.as_deref(), &SystemClock)
            .unwrap_or_else(|e| fail(e));
    let what = match done.what {
        datumesh_http::keydoc::Declared::Added => "added",
        datumesh_http::keydoc::Declared::Closed => "closed",
        _ => "unchanged",
    };
    // Every entry of the function, and whether it is open now: what a publisher must see after closing one.
    let now = SystemClock.now();
    let entries: Vec<String> = done
        .entries
        .iter()
        .map(|e| {
            let open = e.valid_from <= now && e.valid_to.as_ref().is_none_or(|t| now < *t);
            let to = e.valid_to.as_ref().map(|t| format!(",\"valid_to\":\"{t}\"")).unwrap_or_default();
            format!("{{\"licence\":\"{}\",\"open_now\":{open},\"valid_from\":\"{}\"{to}}}", e.licence, e.valid_from)
        })
        .collect();
    let to = done.entry.valid_to.as_ref().map(|t| format!(",\"valid_to\":\"{t}\"")).unwrap_or_default();
    let old = done.old_end.as_ref().map(|t| format!(",\"old_valid_to\":\"{t}\"")).unwrap_or_default();
    println!(
        "{{\"declaration\":\"{what}\",\"entries\":[{}],\"fn\":\"{name}\",\"licence\":\"{licence}\"{old},\"valid_from\":\"{}\"{to}}}",
        entries.join(","),
        done.entry.valid_from
    );
}

fn validate(args: &[String]) {
    let all = args.iter().any(|a| a == "--all");
    let host = args.get(1).filter(|a| !a.starts_with("--")).cloned();
    if all == host.is_some() {
        fail("validate <host> | validate --all");
    }
    let config = Config::from_env().unwrap_or_else(|e| fail(e));
    let mut cc = datumesh_http::client::ClientConfig::default();
    cc.peers = config.peers.clone();
    cc.timeout = config.peer_timeout;
    let validator =
        datumesh_http::domain::Validator::new(datumesh_http::client::Client::new(cc), config.namespaces.clone());
    let s = store(2);
    let now = SystemClock.now();
    let results = match host {
        Some(h) => validator.validate(&s, &h, &now).map(|v| vec![v]),
        None => validator.validate_all(&s, &now),
    }
    .unwrap_or_else(|e| fail(e));
    for v in &results {
        println!("{}", String::from_utf8_lossy(&v.to_json()));
    }
    if results.iter().any(|v| v.failed()) {
        std::process::exit(1);
    }
}

fn serve() {
    let json_logs = std::env::var("DATUMESH_LOG_FORMAT").map(|v| v != "text").unwrap_or(true);
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    if json_logs {
        tracing_subscriber::fmt().json().with_env_filter(filter).init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }
    let config = Config::from_env().unwrap_or_else(|e| fail(e));
    let key_file = std::env::var("DATUMESH_KEY_FILE").unwrap_or_else(|_| fail("DATUMESH_KEY_FILE is not set"));
    read_secret_file(std::path::Path::new(&key_file)).unwrap_or_else(|e| fail(e));
    let listen: SocketAddr = std::env::var("DATUMESH_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:8080".into())
        .parse()
        .unwrap_or_else(|e| fail(format!("DATUMESH_LISTEN: {e}")));
    let pg = store(config.pool_size);
    if std::env::var("DATUMESH_MIGRATE").is_ok_and(|v| v == "1" || v == "true") {
        migrate::apply(&pg).unwrap_or_else(|e| fail(e));
    }
    let store: Arc<dyn Store + Send + Sync> = Arc::new(pg);
    let mut b = Mesh::builder(config, store).signing_key_file(&key_file);
    if let Ok(l) = std::env::var("DATUMESH_LICENCE") {
        b = b.licence(l);
    }
    if let Ok(f) = std::env::var("DATUMESH_FUEL") {
        b = b.fuel(f.parse().unwrap_or_else(|_| fail("DATUMESH_FUEL: a number")));
    }
    b = b.cache_megabytes(
        datumesh_http::config::cache_mb_of(std::env::var("DATUMESH_CACHE_MB").ok()).unwrap_or_else(|e| fail(e)),
    );
    let mesh = b.build().unwrap_or_else(|e| fail(e));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .max_blocking_threads(mesh.config().pool_size + 16)
        .build()
        .unwrap_or_else(|e| fail(e));
    rt.block_on(async move {
        let listener = tokio::net::TcpListener::bind(listen).await.unwrap_or_else(|e| fail(format!("{listen}: {e}")));
        tracing::info!(target: "datumesh_http", %listen, host = %mesh.config().host, pool = mesh.config().pool_size, "serving");
        let shutdown = async {
            let _ = tokio::signal::ctrl_c().await;
        };
        #[cfg(unix)]
        let shutdown = async move {
            let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap_or_else(|e| fail(e));
            tokio::select! {
                _ = shutdown => {}
                _ = term.recv() => {}
            }
        };
        mesh.serve(listener, shutdown).await.unwrap_or_else(|e| fail(e));
    });
}
