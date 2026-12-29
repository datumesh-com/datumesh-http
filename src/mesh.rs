//! [`Mesh`]: the engine, its store and everything the endpoints share; the blocking
//! operations each endpoint is built on, usable as library calls.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use datumesh_core::json::{self, Value};
use datumesh_core::{
    keys_from_response, verify, CellRef, ClassDescriptor, ErrorCode, FunctionDescriptor, KeyDoc, Keys, Receipt,
    SigningKey, Stopped,
};
use datumesh_engine::{Answer, Clock, Engine, EngineError, ManifestPolicy, Runtime, SystemClock};
use datumesh_formula::runtime::FormulaRuntime;
use datumesh_store::Store;

use crate::apikeys::Principal;
use crate::call::{self, Bindings, Bound, Rejection, Target};
use crate::checks::OtherMeshes;
use crate::config::{Config, ConfigError, Rule};
use crate::envelope::{self, Cache, Reply};
use crate::foreign::{host_of, CrossMesh, Foreign, ForeignError, KeyCache};
use crate::jobs::Jobs;
use crate::kept::{Shares, Weighed};
use crate::limit::Limiter;
use crate::metrics::Metrics;
use crate::pool::Pool;

/// Why a mesh could not be built.
#[derive(Debug)]
#[non_exhaustive]
pub enum BuildError {
    /// The configuration.
    Config(ConfigError),
    /// The engine's configuration (the key, its publication in the store, the runtimes).
    Engine(datumesh_engine::ConfigError),
    /// The base URL ([`Config::base_url`]). Since 0.2.0.
    BaseUrl(crate::config::BaseUrlError),
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BuildError::Config(e) => write!(f, "{e}"),
            BuildError::Engine(e) => write!(f, "engine: {e}"),
            BuildError::BaseUrl(e) => write!(f, "configuration: base URL: {e}"),
        }
    }
}

impl std::error::Error for BuildError {}

/// Builds a [`Mesh`].
pub struct MeshBuilder {
    config: Config,
    store: Arc<dyn Store + Send + Sync>,
    key: Option<SigningKey>,
    key_file: Option<PathBuf>,
    runtimes: Vec<Arc<dyn Runtime>>,
    formula: bool,
    clock: Arc<dyn Clock>,
    fuel: Option<u64>,
    licence: Option<String>,
    memo_capacity: Option<usize>,
    cache_megabytes: Option<usize>,
    keep_at_limit: bool,
    others: Option<Arc<dyn OtherMeshes>>,
}

impl std::fmt::Debug for MeshBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeshBuilder").field("host", &self.config.host).finish_non_exhaustive()
    }
}

impl MeshBuilder {
    /// The mesh's signing key.
    pub fn signing_key(mut self, key: SigningKey) -> Self {
        self.key = Some(key);
        self.key_file = None;
        self
    }

    /// The mesh's signing key, from a file of its 32-byte seed (32 bytes or 64 hex digits),
    /// which must have mode 0600.
    pub fn signing_key_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.key_file = Some(path.into());
        self.key = None;
        self
    }

    /// Adds a runtime (the formula runtime is added unless [`MeshBuilder::without_formula`]).
    pub fn runtime(mut self, runtime: Arc<dyn Runtime>) -> Self {
        self.runtimes.push(runtime);
        self
    }

    /// No formula runtime.
    pub fn without_formula(mut self) -> Self {
        self.formula = false;
        self
    }

    /// The clock (default: the system clock).
    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// The engine's fuel per request.
    pub fn fuel(mut self, fuel: u64) -> Self {
        self.fuel = Some(fuel);
        self
    }

    /// The licence of the receipts the engine signs.
    pub fn licence(mut self, licence: impl Into<String>) -> Self {
        self.licence = Some(licence.into());
        self
    }

    /// The engine's memo capacity.
    pub fn memo_capacity(mut self, n: usize) -> Self {
        self.memo_capacity = Some(n);
        self
    }

    /// The megabytes of answers and lists the engine keeps between requests (default 256; the engine's
    /// `cache_bytes`, 1 MB = 1,048,576 bytes), and by it what the mesh keeps beside the engine: at most half of it more for
    /// its own caches of answers, and a quarter more for encoded slices. 0 keeps nothing. A larger value makes repeated
    /// requests faster and the mesh use more memory; a smaller one the opposite. No figure changes, but fewer answers can
    /// be served as `stale` when another mesh cannot be reached: a last good answer not kept is not there. A value too large for a `usize` of bytes
    /// is `usize::MAX`, no bound.
    pub fn cache_megabytes(mut self, mb: usize) -> Self {
        self.cache_megabytes = Some(mb);
        self
    }

    /// Whether the engine keeps what a question had finished when it stopped at its limit (the engine's
    /// `keep_at_limit`): the same question asked again then goes on from there. Off by default: a mesh answers anyone,
    /// and a question that will not end would write to its store at each try. Provisional.
    pub fn keep_at_limit(mut self, keep: bool) -> Self {
        self.keep_at_limit = keep;
        self
    }

    /// Who is asked for the checks of other meshes' cells (SPEC 16.10), in place of the mesh's own cross-mesh resolver: for
    /// a caller that fetches other meshes' cells itself. Provisional.
    pub fn other_meshes(mut self, others: Arc<dyn OtherMeshes>) -> Self {
        self.others = Some(others);
        self
    }

    /// Checks the configuration, builds the engine (its key must be published in the store's
    /// namespace record for the host) and the mesh.
    pub fn build(self) -> Result<Mesh, BuildError> {
        if let Some(u) = &self.config.base_url {
            crate::config::check_base_url(&self.config.host, u).map_err(BuildError::BaseUrl)?;
        }
        self.config.check().map_err(BuildError::Config)?;
        let own_key_id = match (&self.key, &self.key_file) {
            (Some(k), _) => Some(k.key_id().to_string()),
            (None, Some(p)) => std::fs::read(p)
                .ok()
                .and_then(|b| crate::keynames::seed_of_file(&b))
                .map(|s| datumesh_core::SigningKey::from_seed(&s).key_id().to_string()),
            (None, None) => None,
        };
        let keys = Arc::new(KeyCache::default());
        let foreign = Arc::new(Foreign::new(&self.config, self.store.clone(), keys.clone(), self.clock.clone()));
        // Guard patch G4: no member list is stored unless DATUMESH_MANIFEST_STORE_MAX allows it;
        // a read as of a past time stores nothing (G10).
        let manifests = match self.config.manifest_store_max {
            0 => ManifestPolicy::MemberSetOnly,
            n => ManifestPolicy::StoreUpTo(n),
        };
        let mut b = Engine::builder(self.store.clone(), self.config.host.clone())
            .clock(self.clock.clone())
            .manifests(manifests)
            .store_past_reads(false);
        b = match (self.key, &self.key_file) {
            (Some(k), _) => b.signing_key(k),
            (None, Some(p)) => {
                crate::config::read_secret_file(p).map_err(BuildError::Config)?;
                b.signing_key_file(p.clone())
            }
            (None, None) => b,
        };
        let mut runtimes = self.runtimes;
        if self.formula {
            runtimes.push(Arc::new(FormulaRuntime::new(self.store.clone())));
        }
        if self.config.test_cells {
            crate::testrun::install_test_cases(&*self.store, &self.config.host)
                .map_err(|e| BuildError::Config(ConfigError::new("DATUMESH_TEST_CELLS", e)))?;
            runtimes.push(Arc::new(crate::testrun::TestCases { store: self.store.clone() }));
        }
        for rt in runtimes {
            b = b.runtime(Arc::new(CrossMesh::new(rt, foreign.clone())));
        }
        if let Some(f) = self.fuel {
            b = b.fuel(f);
        }
        if let Some(l) = self.licence {
            b = b.licence(l);
        }
        if let Some(n) = self.memo_capacity {
            b = b.memo_capacity(n);
        }
        let cache_bytes = self.cache_megabytes.unwrap_or(crate::config::DEFAULT_CACHE_MB).saturating_mul(1 << 20);
        b = b.cache_bytes(cache_bytes).keep_at_limit(self.keep_at_limit);
        let shares = Shares::of(cache_bytes);
        let engine = Arc::new(b.build().map_err(BuildError::Engine)?);
        foreign.set_engine(Arc::downgrade(&engine));
        let config = self.config;
        let embed = config.embed_url.as_deref().map(crate::embed::EmbedClient::new);
        let inner = Inner {
            generic: RwLock::new(Arc::new(crate::find::stopwords())),
            embed,
            reindex: Mutex::new(()),
            publish_limits: Mutex::new(crate::bundles::Limits::default()),
            relays: Mutex::new(HashMap::new()),
            takeover: Mutex::new(None),
            find: Mutex::new(None),
            value_counts_at: Mutex::new(Some(Instant::now())),
            unnamed: Mutex::new(HashSet::new()),
            series: Mutex::new(crate::series::Memo::default()),
            catalog: Mutex::new(None),
            marks: crate::marks::Marks::default(),
            trust_labels: Mutex::new(HashMap::new()),
            challenges: Mutex::new(crate::keynames::Challenges::default()),
            keys_lock: Mutex::new(()),
            own_key_id,
            pool: Arc::new(Pool::new(config.pool_size)),
            jobs: Jobs::new(config.ttl.job, config.max_jobs),
            limiter: Limiter::new(config.rate.clone()),
            metrics: Metrics::default(),
            listing_lookups: std::sync::atomic::AtomicU64::new(0),
            engine,
            store: self.store,
            clock: self.clock,
            keys,
            foreign,
            others: self.others,
            descriptors: Mutex::new(Weighed::new(shares.descriptors)),
            last_good: Mutex::new(Weighed::new(shares.last_good)),
            infos: (0..SHARDS).map(|_| Mutex::new(Weighed::new(shares.infos / SHARDS))).collect(),
            by_hash: (0..SHARDS).map(|_| Mutex::new(Weighed::new(shares.by_hash / SHARDS))).collect(),
            latest: Latest::new(shares.latest),
            targets: Targets::new(shares.targets),
            follow: Arc::new(crate::follow::Follow::default()),
            slice_bodies: Mutex::new(crate::slice::BodyCache::new(shares.bodies)),
            known: Mutex::new(crate::describe::Index::default()),
            links: Mutex::new(crate::links::Links::default()),
            started: Instant::now(),
            config,
        };
        let mesh = Mesh { inner: Arc::new(inner) };
        // The operator's catalogue, then the index: now, and every 30 s (a bundle or a publish
        // from another process reaches the index within that). The thread stops with the mesh.
        // On a thread of its own: the store's synchronous client must not run on a runtime's thread.
        std::thread::scope(|s| {
            let inner = mesh.inner.clone();
            let _ = s.spawn(move || crate::find::sync_operator_catalog(&inner)).join();
        });
        // The object index (describe of an object id, CONTRACT-round-0.7-P HP2, HP3): on a thread of its own, after
        // its first delay, then every DATUMESH_INDEX_SECS. Requests read the last build.
        let weak = Arc::downgrade(&mesh.inner);
        let delay = mesh.inner.config.index_first_build_delay;
        if delay.is_zero() {
            on_scoped_thread(&mesh.inner, Inner::refresh_index);
        }
        let spawned = std::thread::Builder::new().name("datumesh-object-index".into()).spawn(move || {
            let started = Instant::now();
            loop {
                let Some(inner) = weak.upgrade() else { break };
                if started.elapsed() >= delay {
                    inner.refresh_index();
                }
                drop(inner);
                std::thread::sleep(crate::describe::INDEX_TICK);
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "the object index thread is not started; describe of an object id answers 503");
        }
        // The takeover lists (CONTRACT-0.4.9 H2): built after the series' first delay, then every series refresh
        // interval (the series' knobs, as the takeover lists are read with the series overview).
        let weak = Arc::downgrade(&mesh.inner);
        let (delay, refresh) = (mesh.inner.config.series_first_build_delay, mesh.inner.config.series_refresh);
        let mut last: Option<Instant> = None;
        if delay.is_zero() {
            on_scoped_thread(&mesh.inner, crate::takeover::refresh);
            last = Some(Instant::now());
        }
        let spawned = std::thread::Builder::new().name("datumesh-takeover".into()).spawn(move || {
            let started = Instant::now();
            loop {
                let Some(inner) = weak.upgrade() else { break };
                if started.elapsed() >= delay && last.is_none_or(|t| t.elapsed() >= refresh) {
                    crate::takeover::refresh(&inner);
                    last = Some(Instant::now());
                }
                drop(inner);
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "the takeover thread is not started; the takeover pages answer 503");
        }
        // The catalogue (CONTRACT-classes-round C7 to C9): its root, its `held` text and its pages, built after the catalogue's
        // first delay (at start when there is none), then every refresh interval, on a thread of its own. Requests read the
        // last build. Before the find answers, which take the `held` text from it.
        // The first build is the thread's, never start's (R11): the thread builds at once when there is no delay.
        let (delay, refresh) = (mesh.inner.config.catalog_first_build_delay, mesh.inner.config.catalog_refresh);
        let weak = Arc::downgrade(&mesh.inner);
        let mut wait = delay;
        let spawned = std::thread::Builder::new().name("datumesh-catalog".into()).spawn(move || loop {
            std::thread::sleep(wait);
            let Some(inner) = weak.upgrade() else { break };
            crate::catalog_view::rebuild(&inner, "background");
            drop(inner);
            wait = refresh;
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "the catalogue thread is not started; the catalogue pages are never built");
        }
        // The find answers (CONTRACT-0.4.9 H4): the summary and the empty query's listing, built after the first
        // delay, then every 300 s. Requests read the last build.
        let weak = Arc::downgrade(&mesh.inner);
        let delay = mesh.inner.config.find_first_build_delay;
        let mut last: Option<Instant> = None;
        if delay.is_zero() {
            on_scoped_thread(&mesh.inner, crate::find::refresh);
            last = Some(Instant::now());
        }
        let spawned = std::thread::Builder::new().name("datumesh-find".into()).spawn(move || {
            let started = Instant::now();
            loop {
                let Some(inner) = weak.upgrade() else { break };
                if started.elapsed() >= delay && last.is_none_or(|t| t.elapsed() >= FIND_REFRESH) {
                    crate::find::refresh(&inner);
                    last = Some(Instant::now());
                }
                drop(inner);
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "the find thread is not started; the summary and the empty query answer 503");
        }
        // The names of the stored tests written before 0.4.9 (CONTRACT-0.4.9 H1): once, in batches, on a thread of
        // its own; the rows written from now on are named when they are written.
        let weak = Arc::downgrade(&mesh.inner);
        let spawned = std::thread::Builder::new().name("datumesh-test-names".into()).spawn(move || {
            if let Some(inner) = weak.upgrade() {
                crate::testrun::name_old_tests(&inner);
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "the test naming thread is not started; old tests stay unnamed");
        }
        let weak = Arc::downgrade(&mesh.inner);
        let spawned = std::thread::Builder::new().name("datumesh-index".into()).spawn(move || loop {
            let Some(inner) = weak.upgrade() else { break };
            crate::find::reindex(&inner);
            drop(inner);
            std::thread::sleep(Duration::from_secs(30));
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "the index thread is not started; find sees the catalogue as it is at start");
        }
        // The series overview (G5): the first build at start (unless a delay is set, then after it), then every
        // refresh interval, on a thread of its own (the store's client is synchronous: the first build runs on a
        // scoped thread the caller joins, as the catalogue's does). Requests read the last build; the thread stops
        // with the mesh.
        if !mesh.inner.config.series.is_empty() {
            let weak = Arc::downgrade(&mesh.inner);
            let (delay, refresh) = (mesh.inner.config.series_first_build_delay, mesh.inner.config.series_refresh);
            if delay.is_zero() {
                std::thread::scope(|s| {
                    let inner = mesh.inner.clone();
                    let _ = s.spawn(move || crate::series::rebuild(&inner, "background")).join();
                });
            }
            let mut wait = if delay.is_zero() { refresh } else { delay };
            let spawned = std::thread::Builder::new().name("datumesh-series".into()).spawn(move || loop {
                std::thread::sleep(wait);
                let Some(inner) = weak.upgrade() else { break };
                crate::series::rebuild(&inner, "background");
                drop(inner);
                wait = refresh;
            });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "the series thread is not started; the series overview is never built");
            }
        }
        // C5 (CONTRACT-http-listing L1, decided 27 Nov): the rows of a host the setting does not name are dropped at start,
        // so a removed or emptied list withdraws its listings (logged as unlisted).
        if let Ok(rows) = mesh.inner.store.listed_hosts() {
            for h in rows {
                if mesh.inner.config.listed_meshes.contains(&h.host) {
                    continue;
                }
                // N5 (re-review): each drop is logged with the number of listings it withdraws.
                let count = mesh.inner.store.listings_of(&h.host).map(|v| v.len()).unwrap_or(0);
                match mesh.inner.store.delete_listed_host(&h.host) {
                    Ok(_) => tracing::warn!(target: "datumesh_http", host = %h.host, count, cause = "unlisted",
                        "listing: the host is not in DATUMESH_LISTED_MESHES; its listings are withdrawn"),
                    Err(e) => tracing::warn!(target: "datumesh_http", host = %h.host, error = %e,
                        "listing: the unlisted host's rows are not dropped"),
                }
            }
        }
        // The listing thread (CONTRACT-http-listing L2): only when DATUMESH_LISTED_MESHES names a host. Each listed host is
        // run after the first delay, then every interval. With the list empty nothing runs and no request leaves the mesh.
        if !mesh.inner.config.listed_meshes.is_empty() {
            let weak = Arc::downgrade(&mesh.inner);
            let (first, every) = (mesh.inner.config.listing_first_delay, mesh.inner.config.listing_interval);
            let spawned = std::thread::Builder::new().name("datumesh-listing".into()).spawn(move || {
                std::thread::sleep(first);
                loop {
                    let Some(inner) = weak.upgrade() else { break };
                    for host in inner.config.listed_meshes.clone() {
                        let origin = crate::listing::origin_of(&inner.config, &host);
                        let now = inner.now();
                        let limits = crate::listing::Limits::default();
                        let at = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0);
                        match crate::listing::run_host(&*inner.store, &host, &origin, &limits, &now) {
                            Ok(a) => {
                                let run = crate::metrics::ListingRun { outcome: a.outcome.as_str(), listed: a.listed, at };
                                inner.metrics.record_listing(&host, run);
                                if a.changed_any() {
                                    tracing::info!(target: "datumesh_http", host = %host, added = a.added.len(), changed = a.changed.len(), dropped = a.dropped.len(), "listing: the listed names changed");
                                }
                            }
                            Err(e) => {
                                // C6: a run that fails is recorded too, as `error`, with its time.
                                tracing::warn!(target: "datumesh_http", host = %host, error = %e, "listing: the run failed");
                                let listed = inner.store.listings_of(&host).map(|l| l.len()).unwrap_or(0);
                                inner.metrics.record_listing(&host, crate::metrics::ListingRun { outcome: "error", listed, at });
                            }
                        }
                    }
                    drop(inner);
                    std::thread::sleep(every);
                }
            });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "the listing thread is not started; no mesh is listed");
            }
        }
        Ok(mesh)
    }
}

/// Runs `f` on a thread of its own and waits for it: the first build of a background answer at start, when no
/// delay is set (the store's client is synchronous, so it does not run on the caller's thread).
fn on_scoped_thread(inner: &Arc<Inner>, f: fn(&Inner)) {
    std::thread::scope(|s| {
        let inner = inner.clone();
        let _ = s.spawn(move || f(&inner)).join();
    });
}

/// How often the find thread builds its answers again (CONTRACT-0.4.9 H4).
const FIND_REFRESH: Duration = Duration::from_secs(300);

/// The last `ok` receipt served for a cell, for `stale` answers.
struct LastGood {
    info: Arc<ReceiptInfo>,
    at: Instant,
}

/// What the mesh needs of a receipt it serves, kept by its bytes (content-addressed: never
/// stale): its hash, `asof`, trust and its `ok` envelope.
pub(crate) struct ReceiptInfo {
    pub(crate) hash: String,
    pub(crate) asof: String,
    pub(crate) receipt: Vec<u8>,
    pub(crate) parsed: Receipt,
    pub(crate) trust: datumesh_core::TrustLabel,
    /// The `ok` envelope, the function hash echoed.
    pub(crate) ok: crate::envelope::Bytes,
}

impl ReceiptInfo {
    /// An estimate of the bytes it takes: the receipt, its parsed form (its texts and its payload) and its envelope.
    fn weight(&self) -> usize {
        1_500 + 3 * self.receipt.len() + self.ok.len()
    }
}

/// The parts each cache is split in, so that requests do not wait for one lock.
const SHARDS: usize = 32;

pub(crate) struct Inner {
    pub(crate) config: Config,
    pub(crate) store: Arc<dyn Store + Send + Sync>,
    pub(crate) engine: Arc<Engine>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) pool: Arc<Pool>,
    pub(crate) jobs: Jobs,
    pub(crate) limiter: Limiter,
    pub(crate) metrics: Metrics,
    /// The store lookups of listings made for requests (`datumesh_listing_lookups_total`; none with no listed host).
    pub(crate) listing_lookups: std::sync::atomic::AtomicU64,
    pub(crate) keys: Arc<KeyCache>,
    pub(crate) foreign: Arc<Foreign>,
    /// Who is asked for other meshes' checks, when it is not `foreign`.
    others: Option<Arc<dyn OtherMeshes>>,
    descriptors: Mutex<Weighed<String, Arc<FunctionDescriptor>>>,
    last_good: Mutex<Weighed<String, LastGood>>,
    infos: Vec<Mutex<Weighed<u64, Arc<ReceiptInfo>>>>,
    by_hash: Vec<Mutex<Weighed<String, Arc<ReceiptInfo>>>>,
    latest: Latest,
    targets: Targets,
    /// The store's order-number horizon the caches have caught up with (0.7.1, the stale read; see `follow`).
    pub(crate) follow: Arc<crate::follow::Follow>,
    /// The encoded whole-slice bodies at a past asof (CONTRACT-0.5.1 H1, bounded).
    pub(crate) slice_bodies: Mutex<crate::slice::BodyCache>,
    /// The index of the objects the mesh knows (describe, short ids).
    pub(crate) known: Mutex<crate::describe::Index>,
    /// What points at each class (`linked_from`, 16.8).
    pub(crate) links: Mutex<crate::links::Links>,
    pub(crate) started: Instant,
    /// The generic words `find` never matches values by (CONTRACT-build2-part2-read R3).
    pub(crate) generic: RwLock<Arc<HashSet<String>>>,
    /// The embedding service, when `DATUMESH_EMBED_URL` is set (R2).
    pub(crate) embed: Option<crate::embed::EmbedClient>,
    /// One index pass at a time.
    pub(crate) reindex: Mutex<()>,
    /// The attempts at `POST /bundles`, per host and for the mesh (Build 2 Part 4, P1).
    pub(crate) publish_limits: Mutex<crate::bundles::Limits>,
    /// Where a relayed function's source was read, by function name and hash (Build 2 Part 5, F5).
    pub(crate) relays: Mutex<HashMap<String, (Instant, Option<crate::fnpage::Relay>)>>,
    /// The last build of the takeover thread: the relayed functions of each source domain (CONTRACT-0.4.9 H2).
    pub(crate) takeover: Mutex<Option<Arc<crate::takeover::Lists>>>,
    /// The last build of the find thread: the catalogue summary and the empty query's listing (CONTRACT-0.4.9 H4).
    pub(crate) find: Mutex<Option<Arc<crate::find::Built>>>,
    /// When the value counts of the catalogue were last refreshed (H4: once per `DATUMESH_VALUE_COUNTS_SECS`).
    pub(crate) value_counts_at: Mutex<Option<Instant>>,
    /// The hashes whose stored tests are not all named yet (the naming thread, CONTRACT-0.4.9 H1): their pages read
    /// their tests by call, not by name, until it is done.
    pub(crate) unnamed: Mutex<HashSet<String>>,
    /// The overviews and dictionary orders of the series pages (Build 2 Part 6, G5).
    pub(crate) series: Mutex<crate::series::Memo>,
    /// The catalogue's last build: its root, its `held` text and its pages (CONTRACT-classes-round C7 to C9).
    pub(crate) catalog: Mutex<Option<Arc<crate::catalog_view::Built>>>,
    /// The change marker each periodic job last ran on (CONTRACT-patch-0.6.1 item 6).
    pub(crate) marks: crate::marks::Marks,
    /// The trust label of each receipt hash a calculation has read (CONTRACT-patch-0.6.1 item 7); bounded, see `calc`.
    pub(crate) trust_labels: Mutex<HashMap<String, String>>,
    /// The challenges of `POST /x/keys` issued and not yet used (QUESTIONS-build2 D39).
    pub(crate) challenges: Mutex<crate::keynames::Challenges>,
    /// One registration at a time: the key document is read and written as a whole.
    pub(crate) keys_lock: Mutex<()>,
    /// The id of the mesh's own signing key, when the mesh knows it (a key of another id is a registered one).
    pub(crate) own_key_id: Option<String>,
}

/// A Datumesh mesh: the engine behind the endpoints. Cheap to clone (shared).
#[derive(Clone)]
pub struct Mesh {
    pub(crate) inner: Arc<Inner>,
}

impl std::fmt::Debug for Mesh {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mesh").field("host", &self.inner.config.host).finish_non_exhaustive()
    }
}

/// Bindings looked up once per name and asof within one batch.
pub(crate) struct Memo<'a> {
    inner: &'a Inner,
    seen: std::borrow::Cow<'a, Seen>,
    /// The listings looked up through this memo (N2): each name once.
    listings: std::cell::RefCell<std::collections::BTreeMap<String, Option<datumesh_store::Listing>>>,
}

/// A binding or class a batch looks up: the lookup's result once one succeeded, and the lock held
/// during a lookup, so the batch's chunks, which start together and ask for the same names,
/// make one store round trip per name and asof, not one each.
struct SeenEntry<T> {
    found: std::sync::OnceLock<Option<Arc<T>>>,
    lookup: Mutex<()>,
}

impl<T> Default for SeenEntry<T> {
    fn default() -> Self {
        SeenEntry { found: std::sync::OnceLock::new(), lookup: Mutex::new(()) }
    }
}

/// The lookups a batch has made of one kind (bindings or classes), by name, then asof.
pub(crate) struct SeenMap<T>(RwLock<HashMap<String, SeenAsofs<T>>>);

/// A name's entries in a [`SeenMap`], by asof.
type SeenAsofs<T> = Vec<(String, Arc<SeenEntry<T>>)>;

/// The lookups a batch has made (shared by its chunks): bindings and classes.
#[derive(Default, Clone)]
pub(crate) struct Seen {
    bindings: SeenMap<Bound>,
    classes: SeenMap<call::BoundClass>,
}

impl<T> Default for SeenMap<T> {
    fn default() -> Self {
        SeenMap(RwLock::new(HashMap::new()))
    }
}

impl<T> Clone for SeenMap<T> {
    fn clone(&self) -> Self {
        let m = self.0.read().unwrap_or_else(|p| p.into_inner());
        let copy = m
            .iter()
            .map(|(name, v)| {
                let v = v
                    .iter()
                    .map(|(a, e)| (a.clone(), Arc::new(SeenEntry { found: e.found.clone(), lookup: Mutex::new(()) })))
                    .collect();
                (name.clone(), v)
            })
            .collect();
        SeenMap(RwLock::new(copy))
    }
}

/// What [`SeenMap`] has of a name as of an asof.
enum Held<T> {
    Found(Option<Arc<T>>),
    Entry(Arc<SeenEntry<T>>),
    Full,
}

impl<T> SeenMap<T> {
    /// The result for `fn_name` as of `asof` if found, else its entry (made if there is room:
    /// 64 asofs per name).
    fn held(&self, fn_name: &str, asof: &str) -> Held<T> {
        if let Some(v) = self.0.read().unwrap_or_else(|p| p.into_inner()).get(fn_name) {
            if let Some((_, e)) = v.iter().find(|(a, _)| a == asof) {
                return match e.found.get() {
                    Some(b) => Held::Found(b.clone()),
                    None => Held::Entry(e.clone()),
                };
            }
        }
        let mut m = self.0.write().unwrap_or_else(|p| p.into_inner());
        let v = m.entry(fn_name.to_string()).or_default();
        if let Some((_, e)) = v.iter().find(|(a, _)| a == asof) {
            return Held::Entry(e.clone());
        }
        if v.len() >= 64 {
            return Held::Full;
        }
        let e = Arc::new(SeenEntry::default());
        v.push((asof.to_string(), e.clone()));
        Held::Entry(e)
    }

    /// The result for `fn_name` as of `asof`: as found before, else looked up by `look`, at
    /// most one lookup at a time per name and asof (the others wait for its result). A failed
    /// lookup is not kept: the next request looks the name up again.
    fn lookup(
        &self,
        fn_name: &str,
        asof: &str,
        look: impl FnOnce() -> Result<Option<Arc<T>>, ErrorCode>,
    ) -> Result<Option<Arc<T>>, ErrorCode> {
        let e = match self.held(fn_name, asof) {
            Held::Found(b) => return Ok(b),
            Held::Full => return look(),
            Held::Entry(e) => e,
        };
        let _looking = e.lookup.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(b) = e.found.get() {
            return Ok(b.clone());
        }
        let b = look()?;
        let _ = e.found.set(b.clone());
        Ok(b)
    }
}

impl Seen {
    /// The binding of `fn_name` as of `asof`: see [`SeenMap`].
    pub(crate) fn lookup(
        &self,
        fn_name: &str,
        asof: &str,
        look: impl FnOnce() -> Result<Option<Arc<Bound>>, ErrorCode>,
    ) -> Result<Option<Arc<Bound>>, ErrorCode> {
        self.bindings.lookup(fn_name, asof, look)
    }

    /// The class `name` as of `asof`: see [`SeenMap`].
    fn class_lookup(
        &self,
        name: &str,
        asof: &str,
        look: impl FnOnce() -> Result<Option<Arc<call::BoundClass>>, ErrorCode>,
    ) -> Result<Option<Arc<call::BoundClass>>, ErrorCode> {
        self.classes.lookup(name, asof, look)
    }
}

impl<'a> Memo<'a> {
    pub(crate) fn new(inner: &'a Inner) -> Memo<'a> {
        Memo { inner, seen: std::borrow::Cow::Owned(Seen::default()), listings: Default::default() }
    }

    pub(crate) fn shared(inner: &'a Inner, seen: &'a Seen) -> Memo<'a> {
        Memo { inner, seen: std::borrow::Cow::Borrowed(seen), listings: Default::default() }
    }
}

impl Bindings for Memo<'_> {
    fn pinned(&self, fn_hash: &str) -> Result<Option<Arc<Bound>>, ErrorCode> {
        Bindings::pinned(self.inner, fn_hash)
    }

    fn listing(&self, name: &str) -> Result<Option<datumesh_store::Listing>, crate::listing::ListingError> {
        if let Some(found) = self.listings.borrow().get(name) {
            return Ok(found.clone());
        }
        let found = crate::listing::lookup(self.inner, name)?;
        self.listings.borrow_mut().insert(name.to_string(), found.clone());
        Ok(found)
    }

    fn alias(&self, alias: &str) -> Option<String> {
        Bindings::alias(self.inner, alias)
    }

    fn class(&self, name: &str, asof: &str) -> Result<Option<Arc<call::BoundClass>>, ErrorCode> {
        self.seen.class_lookup(name, asof, || Bindings::class(self.inner, name, asof))
    }

    fn aliases_tx(&self) -> Option<String> {
        Bindings::aliases_tx(self.inner)
    }

    fn lookup(&self, class: &str, label: &str, asof: &str) -> Result<Option<String>, ErrorCode> {
        Bindings::lookup(self.inner, class, label, asof)
    }

    fn lookup_read(&self, class: &str, label: &str, asof: &str, current: bool) -> Result<Option<String>, ErrorCode> {
        Bindings::lookup_read(self.inner, class, label, asof, current)
    }

    fn class_name_of(&self, class_hash: &str, asof: &str) -> Result<Option<String>, ErrorCode> {
        Bindings::class_name_of(self.inner, class_hash, asof)
    }

    fn class_by_hash(&self, class_hash: &str) -> Result<Option<ClassDescriptor>, ErrorCode> {
        Bindings::class_by_hash(self.inner, class_hash)
    }

    fn chain(&self, cell: &CellRef, asof: &str) -> Result<Option<String>, ErrorCode> {
        Bindings::chain(self.inner, cell, asof)
    }

    fn chain_read(&self, cell: &CellRef, asof: &str, current: bool) -> Result<Option<String>, ErrorCode> {
        Bindings::chain_read(self.inner, cell, asof, current)
    }

    fn cached(&self, fn_hash: &str, rest: &str) -> Option<Arc<Target>> {
        self.inner.targets.get(fn_hash, rest)
    }

    fn remember(&self, rest: &str, target: &Arc<Target>) {
        self.inner.targets.put(rest, target);
    }

    fn binding(&self, fn_name: &str, asof: &str) -> Result<Option<Arc<Bound>>, ErrorCode> {
        self.seen.lookup(fn_name, asof, || Bindings::binding(self.inner, fn_name, asof))
    }
}

impl Bindings for Inner {
    fn listing(&self, name: &str) -> Result<Option<datumesh_store::Listing>, crate::listing::ListingError> {
        crate::listing::lookup(self, name)
    }

    fn pinned(&self, fn_hash: &str) -> Result<Option<Arc<Bound>>, ErrorCode> {
        match self.descriptor(fn_hash) {
            Ok(d) => Ok(Some(Arc::new(Bound::new(fn_hash, "", d)))),
            Err(ErrorCode::FnUnavailable) => Ok(None),
            Err(c) => Err(c),
        }
    }

    fn alias(&self, alias: &str) -> Option<String> {
        self.config.aliases.get(alias).cloned()
    }

    fn class(&self, name: &str, asof: &str) -> Result<Option<Arc<call::BoundClass>>, ErrorCode> {
        let c = self.class_binding(name, asof)?;
        if c.is_some() {
            self.hear_of_class(name);
        }
        Ok(c)
    }

    /// The mesh's configured alias map has no snapshot.
    fn aliases_tx(&self) -> Option<String> {
        None
    }

    fn class_name_of(&self, class_hash: &str, asof: &str) -> Result<Option<String>, ErrorCode> {
        match self.store.class_names_bound_to(class_hash, asof) {
            Ok(names) => Ok(names.into_iter().next()),
            Err(_) => Err(ErrorCode::InputUnavailable),
        }
    }

    fn class_by_hash(&self, class_hash: &str) -> Result<Option<ClassDescriptor>, ErrorCode> {
        match self.store.class(class_hash) {
            Ok(Some(bytes)) => ClassDescriptor::from_json(&bytes).map(Some).map_err(|_| ErrorCode::InputUnavailable),
            Ok(None) => Ok(None),
            Err(_) => Err(ErrorCode::InputUnavailable),
        }
    }

    /// A chain's link: the cell read as of `asof` through the engine, computed or stored (K10). Its value is a key
    /// encoding; a cell with no value is `None`.
    fn chain(&self, cell: &CellRef, asof: &str) -> Result<Option<String>, ErrorCode> {
        self.chain_read(cell, asof, false)
    }

    fn chain_read(&self, cell: &CellRef, asof: &str, current: bool) -> Result<Option<String>, ErrorCode> {
        let name = format!("{}/{}", cell.ns, cell.fn_name);
        let Some(b) = Bindings::binding(self, &name, asof)? else { return Ok(None) };
        let c = datumesh_core::Cell {
            ns: cell.ns.clone(),
            fn_name: cell.fn_name.clone(),
            fn_hash: b.fn_hash.clone(),
            args: cell.args.clone(),
        };
        match read_cell(&self.engine, &c, asof, current) {
            Ok(Answer::Receipt(bytes)) => match Receipt::from_json(&bytes).map(|r| r.value().clone()) {
                Ok(datumesh_core::Scalar::String(k)) => Ok(Some(k)),
                _ => Ok(None),
            },
            // The link stopped: the request is answered with that stop.
            Ok(Answer::Stopped(s)) => {
                if let Some(said) = said_of(&s) {
                    crate::call::set_stop(said);
                }
                Ok(None)
            }
            Err(EngineError::Store(_) | EngineError::InputUnavailable { .. }) => Err(ErrorCode::InputUnavailable),
            _ => Ok(None),
        }
    }

    fn lookup(&self, class: &str, label: &str, asof: &str) -> Result<Option<String>, ErrorCode> {
        self.lookup_read(class, label, asof, false)
    }

    fn lookup_read(&self, class: &str, label: &str, asof: &str, current: bool) -> Result<Option<String>, ErrorCode> {
        let Some(c) = Bindings::class(self, class, asof)? else { return Ok(None) };
        let Some(method) = &c.descriptor.lookup else { return Ok(None) };
        let name = format!("{class}/{method}");
        let Some(b) = Bindings::binding(self, &name, asof)? else { return Ok(None) };
        let (ns, fn_name) = name.rsplit_once('/').unwrap_or((&name, ""));
        let mut args = datumesh_core::Args::new();
        args.insert("label".into(), datumesh_core::Arg::Value(datumesh_core::Scalar::String(label.to_string())));
        let cell = datumesh_core::Cell { ns: ns.into(), fn_name: fn_name.into(), fn_hash: b.fn_hash.clone(), args };
        match read_cell(&self.engine, &cell, asof, current) {
            Ok(Answer::Receipt(bytes)) => match Receipt::from_json(&bytes).map(|r| r.value().clone()) {
                Ok(datumesh_core::Scalar::String(k)) => Ok(Some(k)),
                _ => Ok(None),
            },
            // The lookup cell is withdrawn (R1, SPEC 16.7): the label is not_covered with the reason, no receipt.
            Ok(Answer::Withdrawn { reason, .. }) => {
                crate::call::set_label_withdrawn(reason);
                Ok(None)
            }
            Ok(Answer::Stopped(s)) => {
                if let Some(said) = said_of(&s) {
                    crate::call::set_stop(said);
                }
                Ok(None)
            }
            Err(EngineError::Store(_) | EngineError::InputUnavailable { .. }) => Err(ErrorCode::InputUnavailable),
            _ => Ok(None),
        }
    }

    fn cached(&self, fn_hash: &str, rest: &str) -> Option<Arc<Target>> {
        self.targets.get(fn_hash, rest)
    }

    fn remember(&self, rest: &str, target: &Arc<Target>) {
        self.targets.put(rest, target);
    }

    fn binding(&self, fn_name: &str, asof: &str) -> Result<Option<Arc<Bound>>, ErrorCode> {
        let mut failed = None;
        if self.foreign.is_foreign(fn_name) {
            if let Err(e) = self.foreign.ensure_name(fn_name) {
                tracing::warn!(target: "datumesh_http", name = fn_name, detail = %e.detail, "cross-mesh binding");
                // `Bindings::binding` answers a bare code: the detail of E_FOREIGN_UNAVAILABLE
                // waits on this thread for `rejection`, which answers on the same thread.
                FOREIGN_DETAIL.with(|d| d.set(e.foreign_detail()));
                failed = Some(e.code);
            }
        }
        let b = self.store.resolve_binding(fn_name, asof).map_err(|e| {
            tracing::warn!(target: "datumesh_http", error = %e, "resolve_binding");
            ErrorCode::InputUnavailable
        })?;
        // The other mesh is unreachable: a binding imported before still names the cell
        // (whose answer is then stale or an error), else the name cannot be resolved.
        if let (Some(code), None) = (failed, &b) {
            return Err(code);
        }
        match b {
            None => Ok(None),
            Some(b) => {
                let d = self.descriptor(&b.fn_hash)?;
                Ok(Some(Arc::new(Bound::new(b.fn_hash, b.tx, d))))
            }
        }
    }
}

thread_local! {
    /// Why the other mesh could not be reached, from the last cross-mesh name resolution on
    /// this thread (see `Inner::binding` and `Inner::rejection`).
    static FOREIGN_DETAIL: std::cell::Cell<Option<datumesh_core::ForeignDetail>> = const { std::cell::Cell::new(None) };
}

/// Latest answers by key: the receipt and the asof answered at.
type LatestShard = RwLock<HashMap<String, (Arc<ReceiptInfo>, String)>>;

/// The latest answers of local stored cells, as of when they were answered: such an answer
/// stands for every later asof until a version of the cell is added, which the mesh is told
/// of ([`Mesh::stored_version_added`]), as the engine's memo is. It saves the engine's work
/// (the cell id, the memo) on the hottest path: warm gets of stored cells.
struct Latest {
    shards: Vec<LatestShard>,
    /// The keys of each cell's answers, with their weight: at most `most` bytes in all, then it starts afresh.
    by_cell: Mutex<ByCell>,
    most: usize,
}

/// The keys of [`Latest`] by cell id, and what the answers weigh.
#[derive(Default)]
struct ByCell {
    keys: HashMap<String, Vec<(String, usize)>>,
    bytes: usize,
}

impl Latest {
    fn new(most: usize) -> Latest {
        Latest {
            shards: (0..SHARDS).map(|_| RwLock::new(HashMap::new())).collect(),
            by_cell: Mutex::new(ByCell::default()),
            most,
        }
    }

    fn shard(&self, key: &str) -> &LatestShard {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut h);
        &self.shards[(h.finish() % self.shards.len() as u64) as usize]
    }

    /// The answer for `key` as of `a`, if one answered as of `a` or earlier is held.
    fn get(&self, key: &str, a: &str) -> Option<Arc<ReceiptInfo>> {
        let m = self.shard(key).read().unwrap_or_else(|p| p.into_inner());
        let (info, at) = m.get(key)?;
        (a >= at.as_str()).then(|| info.clone())
    }

    fn put(&self, key: String, cell_id: String, info: Arc<ReceiptInfo>, at: String) {
        let weight = info.weight() + 2 * key.len() + cell_id.len();
        if weight > self.most {
            return;
        }
        // The keys first and held, so that a cell forgotten meanwhile leaves no answer without its key.
        let mut b = self.by_cell.lock().unwrap_or_else(|p| p.into_inner());
        if b.bytes + weight > self.most {
            self.empty(&mut b);
        }
        let ByCell { keys, bytes } = &mut *b;
        let of = keys.entry(cell_id).or_default();
        match of.iter_mut().find(|(k, _)| *k == key) {
            Some((_, w)) => *bytes = *bytes - std::mem::replace(w, weight) + weight,
            None => {
                of.push((key.clone(), weight));
                *bytes += weight;
            }
        }
        self.shard(&key).write().unwrap_or_else(|p| p.into_inner()).insert(key, (info, at));
    }

    fn forget(&self, cell_id: &str) {
        let mut b = self.by_cell.lock().unwrap_or_else(|p| p.into_inner());
        for (k, w) in b.keys.remove(cell_id).unwrap_or_default() {
            b.bytes -= w;
            self.shard(&k).write().unwrap_or_else(|p| p.into_inner()).remove(&k);
        }
    }

    fn clear(&self) {
        self.empty(&mut self.by_cell.lock().unwrap_or_else(|p| p.into_inner()));
    }

    fn empty(&self, b: &mut ByCell) {
        *b = ByCell::default();
        for s in &self.shards {
            s.write().unwrap_or_else(|p| p.into_inner()).clear();
        }
    }
}

/// Cell URI rests already parsed, by function hash (parsing depends on the signature
/// alone): resolving a hot cell costs a binding lookup and no parse.
struct Targets {
    shards: Vec<TargetShard>,
}

/// Parsed targets by function hash and rest.
type TargetShard = RwLock<Weighed<(String, String), Arc<Target>>>;

impl Targets {
    fn new(most: usize) -> Targets {
        Targets { shards: (0..SHARDS).map(|_| RwLock::new(Weighed::new(most / SHARDS))).collect() }
    }

    fn shard(&self, rest: &str) -> &TargetShard {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        rest.hash(&mut h);
        &self.shards[(h.finish() % self.shards.len() as u64) as usize]
    }

    fn get(&self, fn_hash: &str, rest: &str) -> Option<Arc<Target>> {
        let key = (fn_hash.to_string(), rest.to_string());
        self.shard(rest).read().unwrap_or_else(|p| p.into_inner()).get(&key).cloned()
    }

    fn put(&self, rest: &str, t: &Arc<Target>) {
        // The rest, the URI and the key, and the arguments twice, each in a map of its own.
        let weight = 2_000 + 6 * rest.len();
        let key = (t.bound.fn_hash.clone(), rest.to_string());
        self.shard(rest).write().unwrap_or_else(|p| p.into_inner()).insert(key, t.clone(), weight);
    }
}

/// The key of a cell's last good answer: the function hash and the URI (without asof: the
/// last good answer is kept for requests about now only).
fn last_good_key(t: &Target) -> String {
    t.cell_key().to_string()
}

/// A read a request makes inside it (a chain's link, a lookup): current when the request named no
/// asof (`asof` is then its arrival), else as of the named asof, storing nothing when past (G10).
fn read_cell(engine: &Engine, cell: &datumesh_core::Cell, asof: &str, current: bool) -> Result<Answer, EngineError> {
    if current {
        engine.get_cell_current(cell, asof)
    } else {
        engine.get_cell(cell, Some(asof))
    }
}

/// What the envelope says of a cell that stopped (5.5): the text, and the call of the cell whose own formula stopped; or what
/// the other mesh said, as it said it. `None` for a text no envelope carries, which the engine does not answer.
pub(crate) fn said_of(s: &datumesh_engine::Stopped) -> Option<Stopped> {
    if let Some(said) = &s.said {
        return Some(said.clone());
    }
    let said = Stopped::new(&s.text).ok()?;
    said.with_cell(&call::canonical_call(&s.cell.function_name(), &s.cell.args)).ok()
}

/// The engine's error as an envelope code (the engine's table, "For the HTTP layer").
pub(crate) fn engine_code(e: &EngineError) -> (bool, ErrorCode) {
    match e {
        EngineError::Invalid(e) if envelope::is_request_code(e.code()) => (true, e.code()),
        EngineError::Invalid(e) if envelope::is_error_code(e.code()) => (false, e.code()),
        EngineError::NameUnresolved { .. } => (false, ErrorCode::FnUnavailable),
        EngineError::UndeclaredInput { .. } => (false, ErrorCode::InputUndeclared),
        EngineError::Sign(e) if envelope::is_error_code(e.code()) => (false, e.code()),
        EngineError::Store(_) | EngineError::InputUnavailable { .. } => (false, ErrorCode::InputUnavailable),
        _ => (false, ErrorCode::EvalUnavailable),
    }
}

/// The failure of a cross-mesh fetch inside an evaluation that got no response (ForeignError::eval), if `e` is one.
pub(crate) fn foreign_failure(e: &EngineError) -> Option<ForeignError> {
    let code = engine_code(e).1;
    let detail = match e {
        _ if code != ErrorCode::ForeignUnavailable => return None,
        EngineError::Invalid(c) => c.detail().strip_prefix("cross-mesh: ").unwrap_or(c.detail()).to_string(),
        other => other.to_string(),
    };
    Some(ForeignError { code, detail })
}

impl Inner {
    /// Who is asked for other meshes' checks (16.10): nobody when the mesh reads no other mesh.
    pub(crate) fn other_meshes(&self) -> Option<&dyn OtherMeshes> {
        match &self.others {
            Some(others) => Some(&**others),
            None => self.config.cross_mesh.then_some(&*self.foreign as &dyn OtherMeshes),
        }
    }

    /// The reader an answer with checks is for, as far as the configured rules tell readers apart: none when there are no
    /// rules, and every reader is given the same.
    pub(crate) fn reader_of(&self, principal: Option<&Principal>) -> Option<String> {
        principal.filter(|_| !self.config.policy.rules.is_empty()).map(|p| p.id.clone())
    }

    pub(crate) fn now(&self) -> String {
        self.clock.now()
    }

    /// Whether the stored tests of `fn_hash` are not all named yet (see [`Inner::unnamed`]).
    pub(crate) fn is_unnamed(&self, fn_hash: &str) -> bool {
        self.unnamed.lock().unwrap_or_else(|p| p.into_inner()).contains(fn_hash)
    }

    /// A descriptor by hash (cached: content-addressed).
    pub(crate) fn descriptor(&self, fn_hash: &str) -> Result<Arc<FunctionDescriptor>, ErrorCode> {
        if let Some(d) = self.descriptors.lock().unwrap_or_else(|p| p.into_inner()).get(fn_hash) {
            return Ok(d.clone());
        }
        let bytes = self.store.descriptor(fn_hash).ok_or(ErrorCode::FnUnavailable)?;
        // A Python function in a build without core's `python` feature is read as a stored stand-in (0.7.1): its cells
        // are answered from the store only. The cache is keyed by the stored hash, never the stand-in's.
        let d = Arc::new(crate::unrunnable::descriptor(&bytes).map_err(|_| ErrorCode::FnUnavailable)?);
        let mut m = self.descriptors.lock().unwrap_or_else(|p| p.into_inner());
        // Its texts twice over: the parsed form holds each apart.
        m.insert(fn_hash.to_string(), d.clone(), 1_000 + 3 * bytes.len());
        Ok(d)
    }

    /// The `ok` reply with a receipt, remembered for `stale` answers.
    fn ok_reply(
        &self,
        target: &Target,
        info: Arc<ReceiptInfo>,
        a: &str,
        now: &str,
        private: bool,
        link: bool,
    ) -> Reply {
        let mut reply = Reply::json(200, info.ok.clone(), Cache::Immutable);
        if target.asof().is_none() {
            let mut lg = self.last_good.lock().unwrap_or_else(|p| p.into_inner());
            let key = last_good_key(target);
            let weight = info.weight() + key.len();
            lg.insert(key, LastGood { info, at: Instant::now() }, weight);
        }
        self.cache_rules(&mut reply, target, a, now, private, link);
        reply
    }

    /// Remembers the answer as of now `a` for a local stored cell, when it is the cell's
    /// latest version (a version with a later `tx` would answer later asofs).
    fn remember_latest(&self, target: &Target, info: &Arc<ReceiptInfo>, a: &str) {
        match self.store.latest(target.cell_id()) {
            Ok(Some(v)) if v.receipt_hash == info.hash => {
                self.latest.put(
                    target.cell_key().to_string(),
                    target.cell_id().to_string(),
                    info.clone(),
                    a.to_string(),
                );
            }
            _ => {}
        }
    }

    /// A stored version was added for `cell_id`: the engine's memo, the latest answers and
    /// the latest answers forget what rests on it.
    ///
    /// Since 0.7.1 the order number of the cell's latest version, read before the telling, is recorded as told,
    /// so that the next request's catch-up ([`Inner::catch_up`]) does not clear for it.
    pub(crate) fn version_added(&self, cell_id: &str) {
        let seq = self.store.latest(cell_id).ok().flatten().map(|v| v.seq);
        self.engine.stored_version_added(cell_id);
        self.latest.forget(cell_id);
        self.index_stored_now(cell_id);
        if let Some(seq) = seq {
            self.follow.told(seq);
        }
    }

    /// Catches the mesh's memory up with the store before a request (0.7.1, the stale read; see `follow`): one
    /// read of the store's horizon, and when another process wrote since, the engine's memo, the latest answers
    /// and the past slice bodies are cleared (then true). Blocking (a store read).
    pub(crate) fn catch_up(&self) -> bool {
        self.follow.catch_up(&*self.store, || self.forget_answers(), |seq| self.engine.memo_known_through(seq))
    }

    /// Forgets every answer held in memory: the engine's memo, the latest answers and the past slice bodies.
    /// Descriptors, receipts and parsed targets are content-addressed and stay.
    fn forget_answers(&self) {
        self.engine.clear_memo();
        self.latest.clear();
        self.slice_bodies.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }

    /// The receipt's hash, asof, trust and `ok` envelope (cached by its bytes).
    pub(crate) fn receipt_info(&self, bytes: &[u8]) -> Option<Arc<ReceiptInfo>> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut h);
        let key = h.finish();
        let shard = &self.infos[(key % self.infos.len() as u64) as usize];
        if let Some(i) = shard.lock().unwrap_or_else(|p| p.into_inner()).get(&key) {
            if i.receipt == bytes {
                return Some(i.clone());
            }
        }
        let r = Receipt::from_json(bytes).ok()?;
        let trust = envelope::trust_label_of(&r, &self.config.host);
        let ok = envelope::with_fn_hash(datumesh_core::Answer::ok(r.clone(), trust), Some(&r.cell().fn_hash)).to_json();
        let info = Arc::new(ReceiptInfo {
            hash: r.hash().to_string(),
            asof: r.asof().to_string(),
            receipt: bytes.to_vec(),
            parsed: r,
            trust,
            ok: ok.into(),
        });
        let mut m = shard.lock().unwrap_or_else(|p| p.into_inner());
        m.insert(key, info.clone(), info.weight());
        Some(info)
    }

    /// A receipt's info by its hash: from the cache, else the store.
    pub(crate) fn receipt_info_by_hash(&self, hash: &str) -> Option<Arc<ReceiptInfo>> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        hash.hash(&mut h);
        let shard = &self.by_hash[(h.finish() % self.by_hash.len() as u64) as usize];
        if let Some(i) = shard.lock().unwrap_or_else(|p| p.into_inner()).get(hash) {
            return Some(i.clone());
        }
        let bytes = self.store.receipt(hash)?;
        let info = self.receipt_info(&bytes)?;
        let mut m = shard.lock().unwrap_or_else(|p| p.into_inner());
        m.insert(hash.to_string(), info.clone(), info.weight());
        Some(info)
    }

    /// The reply to a request the call parser rejected.
    pub(crate) fn rejection(&self, r: Rejection, asof: Option<&str>) -> Reply {
        self.rejection_to(r, asof, None)
    }

    /// As [`Inner::rejection`], for `principal`.
    pub(crate) fn rejection_to(&self, r: Rejection, asof: Option<&str>, principal: Option<&Principal>) -> Reply {
        // A cell read to resolve the request (a chain's link, a lookup) stopped.
        if let (Rejection::Error(ErrorCode::NameUnbound), Some(said)) = (r, crate::call::take_stop()) {
            let (said, by_reader) = self.told_to(said, principal);
            let max_age = self.config.ttl.latest_max_age.as_secs();
            let cache = if by_reader { Cache::Private } else { Cache::Public(max_age) };
            return envelope::answer_reply(&datumesh_core::Answer::stopped(said), cache);
        }
        match r {
            Rejection::BadRequest(c) => envelope::bad_request_reply(c),
            Rejection::NotCovered => {
                let _ = asof;
                let fault = crate::call::take_fault();
                Reply::json(404, envelope::not_covered(fault), Cache::Public(self.config.ttl.latest_max_age.as_secs()))
            }
            Rejection::Error(ErrorCode::NameUnbound) => match crate::call::take_label_withdrawn() {
                Some(reason) => match datumesh_core::Answer::label_withdrawn(&reason) {
                    Ok(a) => envelope::answer_reply(&a, Cache::Public(self.config.ttl.latest_max_age.as_secs())),
                    Err(_) => envelope::name_unbound_reply(self.config.ttl.latest_max_age.as_secs()),
                },
                None => envelope::name_unbound_reply(self.config.ttl.latest_max_age.as_secs()),
            },
            Rejection::Error(ErrorCode::ForeignUnavailable) => {
                // The other mesh could not be reached while resolving the name (spec-0.4.3).
                let d = FOREIGN_DETAIL.with(|d| d.take()).unwrap_or(datumesh_core::ForeignDetail::Network);
                envelope::answer_reply(&datumesh_core::Answer::foreign_unavailable(d), Cache::NoStore)
            }
            Rejection::Error(c) => envelope::error_reply(c),
        }
    }

    /// The licence and payment rules for a target and principal: a refusal, and whether the
    /// answer depends on who asks.
    pub(crate) fn policy(&self, target: &Target, principal: Option<&Principal>) -> (Option<Reply>, bool) {
        if self.config.policy.rules.is_empty() {
            return (None, false);
        }
        match self.config.policy.rule(&target.fn_name()) {
            None => (None, false),
            Some(Rule::Principals(ps)) => {
                if principal.is_some_and(|p| ps.contains(&p.id)) {
                    (None, true)
                } else {
                    let a = envelope::with_fn_hash(datumesh_core::Answer::unlicensed(), Some(&target.bound.fn_hash));
                    (Some(envelope::answer_reply(&a, Cache::Private)), true)
                }
            }
            Some(Rule::Price { amount, currency }) => {
                let authorise = format!("{}/pay/{}", self.config.origin(), target.cell_id());
                let quote = datumesh_core::Quote { amount: amount.clone(), currency: currency.clone(), authorise };
                let a =
                    envelope::with_fn_hash(datumesh_core::Answer::payment_required(quote), Some(&target.bound.fn_hash));
                (Some(envelope::answer_reply(&a, Cache::Private)), true)
            }
        }
    }

    /// What a stop says to this reader (5.5): without its cell when the answer to that cell would be a refusal for them. The
    /// configured rules alone decide it, nothing is evaluated. Also whether it depends on who asks.
    pub(crate) fn told_to(&self, mut said: Stopped, principal: Option<&Principal>) -> (Stopped, bool) {
        let name = said.cell.as_deref().and_then(|c| c.split(['(', '@']).next()).unwrap_or_default();
        let (refused, by_reader) = match self.config.policy.rule(name) {
            None => (false, false),
            Some(Rule::Principals(ps)) => (!principal.is_some_and(|p| ps.contains(&p.id)), true),
            Some(Rule::Price { .. }) => (true, false),
        };
        if refused {
            said.cell = None;
        }
        (said, by_reader)
    }

    /// A job's kept reply for `principal`, who need not be the one it was made for: a stop loses the cell that this reader may
    /// not receive.
    pub(crate) fn kept_for(&self, mut reply: Reply, principal: Option<&Principal>) -> Reply {
        if self.config.policy.rules.is_empty() || reply.status != 404 {
            return reply;
        }
        let Ok(Value::Object(mut members)) = json::parse(&reply.body) else { return reply };
        let said = members.iter().find(|(k, _)| k == "stop").and_then(|(_, stop)| {
            let (text, cell) = (stop.get("text")?.as_str()?, stop.get("cell")?.as_str()?);
            Stopped::new(text).and_then(|s| s.with_cell(cell)).ok()
        });
        let Some(said) = said else { return reply };
        if self.told_to(said, principal).0.cell.is_none() {
            for (k, stop) in members.iter_mut() {
                if let ("stop", Value::Object(m)) = (k.as_str(), stop) {
                    m.retain(|(k, _)| k != "cell");
                }
            }
            reply.body = Value::Object(members).to_jcs().into();
        }
        reply
    }

    /// Answers a `/cell` request (blocking; no budget: see [`Mesh::cell`]). `on_target` is
    /// told the request description as soon as it is known (for `pending`).
    pub(crate) fn answer(
        &self,
        rest: &str,
        principal: Option<&Principal>,
        bindings: &dyn Bindings,
        now: &str,
        on_target: &mut dyn FnMut(&Target),
    ) -> Reply {
        self.answer_with(rest, principal, bindings, now, on_target, true)
    }

    /// As [`Inner::answer`]; without the canonical link when `link` is false (a batch's
    /// envelopes have no headers).
    pub(crate) fn answer_with(
        &self,
        rest: &str,
        principal: Option<&Principal>,
        bindings: &dyn Bindings,
        now: &str,
        on_target: &mut dyn FnMut(&Target),
        link: bool,
    ) -> Reply {
        let current = call::is_current(rest.split_once('?').map(|(_, q)| q));
        self.whole(now, current, |now, again| self.answer_once(rest, principal, bindings, now, on_target, link, again))
    }

    /// As [`Inner::answer_with`] for a batch's request that has become a job: worked out, never answered from a running
    /// job, which may be this very one.
    pub(crate) fn answer_job(
        &self,
        rest: &str,
        principal: Option<&Principal>,
        bindings: &dyn Bindings,
        now: &str,
    ) -> Reply {
        let current = call::is_current(rest.split_once('?').map(|(_, q)| q));
        self.whole(now, current, |now, _| self.answer_once(rest, principal, bindings, now, &mut |_| {}, false, true))
    }

    /// [`Foreign::whole`]: a question that could not be ended is an error that may pass, with what it fetched kept.
    pub(crate) fn whole<T: From<Reply>>(&self, now: &str, current: bool, ask: impl FnMut(&str, bool) -> T) -> T {
        let answer = self.foreign.whole(now, current, ask);
        answer.unwrap_or_else(|| envelope::error_reply(ErrorCode::InputUnavailable).into())
    }

    /// The reply of an answer without a receipt that needs another mesh's cell and cannot have it.
    pub(crate) fn foreign_reply(&self, e: &ForeignError, principal: Option<&Principal>) -> Reply {
        let a = match (crate::foreign::take_stopped(), e.foreign_detail()) {
            (Some(said), _) => Ok(datumesh_core::Answer::stopped(self.told_to(said, principal).0)),
            (None, Some(d)) => Ok(datumesh_core::Answer::foreign_unavailable(d)),
            (None, None) if e.code == crate::foreign::NAMESPACE_SUSPENDED => {
                datumesh_core::Answer::not_covered().with_error(e.code)
            }
            (None, None) => return envelope::error_reply(e.code),
        };
        a.map_or_else(|_| envelope::error_reply(e.code), |a| envelope::answer_reply(&a, Cache::NoStore))
    }

    /// [`Inner::answer_with`] as of `now`; `again`: the question was asked before, as of an earlier instant.
    #[allow(clippy::too_many_arguments)]
    fn answer_once(
        &self,
        rest: &str,
        principal: Option<&Principal>,
        bindings: &dyn Bindings,
        now: &str,
        on_target: &mut dyn FnMut(&Target),
        link: bool,
        again: bool,
    ) -> Reply {
        // A listed name is refused as a read is (CONTRACT-http-listing L6, B1): in a batch too, and through an alias.
        let alias = |a: &str| bindings.alias(a);
        let asked = rest;
        let (rest, _) = call::split_checks(asked);
        match crate::listing::checked_in(self, bindings, &alias, rest) {
            Ok(Some(l)) => return crate::listing::refusal(&l),
            Ok(None) => {}
            Err(_) => return crate::listing::unavailable(),
        }
        let target = match call::resolve_asking(asked, now, &self.config.aliases, bindings, false) {
            Ok(t) => t,
            // `N[label]` with no method is the object's describe (K8, the classes round). A raw `[`/`]` is not
            // a name, so the cell URI's name check refuses it as E_CANON_NAME before this form is seen; the
            // class part is what must be a name here.
            Err(Rejection::BadRequest(code @ (ErrorCode::ParseUri | ErrorCode::CanonName)))
                if crate::call::url_decode(rest).is_some_and(|d| {
                    crate::describe::label_form(&d)
                        .is_some_and(|(class, _, _)| datumesh_core::lexical::check_function_name(&class, "$").is_ok())
                }) =>
            {
                let text = crate::call::url_decode(rest).unwrap_or_default();
                if let Some(reply) = self.describe_label(bindings, &text, now) {
                    return reply;
                }
                return self.rejection(Rejection::BadRequest(code), None);
            }
            Err(r) => return self.rejection_to(r, None, principal),
        };
        on_target(&target);
        let (refused, private) = self.policy(&target, principal);
        let reply = match refused {
            Some(r) => r,
            // Asked again, the running job of this request may be this very question.
            None => match (!again).then(|| self.reused(&target, principal)).flatten() {
                Some(r) => return self.kept_for(r, principal),
                None => {
                    let reply = self.answer_target(&target, now, principal, private, link);
                    match target.checks.then(|| self.checks_beside(&reply, &target, now, principal)).flatten() {
                        Some(checks) => envelope::with_checks(reply, &checks),
                        None => reply,
                    }
                }
            },
        };
        // What the request resolved is per request: the answers are built from cached bytes.
        match &target.resolved {
            Some(r) => envelope::with_resolved(reply, r),
            None => reply,
        }
    }

    /// The reply of a request matching a job (CONTRACT-patch-0.6.1 4a): a running job's `pending` with its
    /// own id, poll URL and a fresh estimate; a done job's envelope, for a request that names an asof.
    fn reused(&self, target: &Target, principal: Option<&Principal>) -> Option<Reply> {
        let request = crate::http::request_of(target)?;
        match self.jobs.reuse(&request, target.asof().is_some(), self.reader_of(principal).as_deref())? {
            crate::jobs::Reuse::Running(id, request, elapsed) => {
                let poll = format!("{}/jobs/{id}", self.config.origin());
                let est = self.jobs.estimate(elapsed);
                match datumesh_core::Pending::new(&id, est, &poll, request) {
                    Ok(p) => Some(Reply::json(202, envelope::pending(&p), Cache::NoStore)),
                    Err(_) => Some(envelope::error_reply(ErrorCode::EvalUnavailable)),
                }
            }
            crate::jobs::Reuse::Done(r) => Some(r),
        }
    }

    /// Answers a resolved target as of its asof (or `now`), for `principal`.
    pub(crate) fn answer_target(
        &self,
        target: &Target,
        now: &str,
        principal: Option<&Principal>,
        private: bool,
        link: bool,
    ) -> Reply {
        let a = target.asof().unwrap_or(now);
        let stored = target.bound.descriptor.lang == "stored";
        let local = stored && !self.foreign.is_foreign(&target.cell.ns);
        // The latest cache serves only a request that names no asof (third review): a named asof goes through
        // the engine, which passes the store's barrier, so no answer to it is cached from a write the store
        // has not yet told the mesh of.
        if local && target.asof().is_none() {
            if let Some(info) = self.latest.get(target.cell_key(), a) {
                let mut reply = Reply::json(200, info.ok.clone(), Cache::Immutable);
                self.cache_rules(&mut reply, target, a, now, private, link);
                return reply;
            }
        }
        if let Err(e) = self.foreign.prepare(&target.cell, stored, target.asof()) {
            return self.unavailable(target, e, principal);
        }
        // Since 0.2.1: before computing another mesh's function, its publisher's key document
        // (its declarations, SPEC 8.5), fetched again after its TTL.
        if !stored {
            if let Err(e) = self.foreign.ensure_publisher(&target.cell.ns) {
                return self.unavailable(target, e, principal);
            }
        }
        let mut attempt = 0;
        loop {
            // A request that names an asof, past or future, stores nothing (G10, second review B1); only a
            // request with no asof is current, at its arrival.
            let r = match target.asof() {
                Some(t) => self.engine.get_cell(&target.cell, Some(t)),
                None => self.engine.get_cell_current(&target.cell, now),
            };
            if !stored {
                self.foreign.look_ahead(|ahead| drop(self.engine.get_cell(&target.cell, Some(ahead))));
            }
            let inval = self.foreign.take_invalidated();
            for id in &inval {
                self.version_added(id);
            }
            // As of this instant nothing more is seen when the whole question is asked again.
            if !inval.is_empty() && attempt < 2 && !crate::foreign::asks_again() {
                attempt += 1;
                continue;
            }
            // A named asof's answer from a stored cell must be the store's own version as of it (third review:
            // the engine's memo can hold a version the store has since recorded). A mismatch drops the memo
            // entry and answers again; an answer still unverified is never cached as immutable.
            let unverified = self.named_stale(target, &r);
            if unverified && attempt < 2 {
                self.version_added(&target.cell.id());
                attempt += 1;
                continue;
            }
            // A formula cell answered: the describe index learns of it (CONTRACT-1.8b H4).
            if !stored && matches!(r, Ok(Answer::Receipt(_))) {
                self.index_cell_now(&target.cell);
            }
            return match r {
                Ok(Answer::Receipt(bytes)) => {
                    let Some(info) = self.receipt_info(&bytes) else {
                        return envelope::error_answer_reply(ErrorCode::EvalUnavailable, Some(&target.bound.fn_hash));
                    };
                    // A stored value recorded before the rule of 8.1, of another type than its function's: not served.
                    let declared = target.bound.descriptor.signature.returns.ty;
                    if stored && info.parsed.value().ty() != declared {
                        tracing::warn!(target: "datumesh_http", cell = target.rest(), receipt = %info.hash, declared = declared.as_str(), "a stored value of another type than its function's");
                        return envelope::error_answer_reply(ErrorCode::ReturnType, Some(&target.bound.fn_hash));
                    }
                    if attempt < 2 {
                        match self.foreign.refresh_deps_counted(
                            &info.hash,
                            a,
                            target.asof().is_some(),
                            Some(&self.metrics),
                        ) {
                            Ok(true) => {
                                for id in self.foreign.take_invalidated() {
                                    self.version_added(&id);
                                }
                                if !crate::foreign::asks_again() {
                                    attempt += 1;
                                    continue;
                                }
                            }
                            Ok(false) => {}
                            Err(e) => return self.unavailable(target, e, principal),
                        }
                    }
                    if local && target.asof().is_none() {
                        self.remember_latest(target, &info, a);
                    }
                    let mut reply = self.ok_reply(target, info, a, now, private, link);
                    if unverified {
                        reply.cache = Cache::NoStore;
                    }
                    reply
                }
                Ok(Answer::Withdrawn { receipt, reason: _ }) => {
                    // R1: the cell's latest version is a withdrawal: `not_covered` with the withdrawal, its trust and reason.
                    let built = datumesh_core::Withdrawal::from_json(&receipt).ok().and_then(|w| {
                        let trust = envelope::trust_label_of_withdrawal(&w, &self.config.host);
                        datumesh_core::Answer::withdrawn(w, trust).ok()
                    });
                    let Some(ans) = built else {
                        return envelope::error_answer_reply(ErrorCode::EvalUnavailable, Some(&target.bound.fn_hash));
                    };
                    let ans = envelope::with_fn_hash(ans, Some(&target.bound.fn_hash));
                    let mut reply = envelope::answer_reply(&ans, Cache::Public(0));
                    self.cache_rules(&mut reply, target, a, now, private, link);
                    if target.asof().is_some() {
                        reply.cache = if private {
                            Cache::Private
                        } else {
                            Cache::Public(self.config.ttl.latest_max_age.as_secs())
                        };
                    }
                    reply
                }
                Ok(r @ (Answer::NotCovered { .. } | Answer::Stopped(_))) => {
                    let (ans, by_reader) = match r {
                        Answer::Stopped(s) => {
                            let Some(said) = said_of(&s) else {
                                return envelope::error_answer_reply(
                                    ErrorCode::EvalUnavailable,
                                    Some(&target.bound.fn_hash),
                                );
                            };
                            let (said, by_reader) = self.told_to(said, principal);
                            (datumesh_core::Answer::stopped(said), by_reader)
                        }
                        Answer::NotCovered { fault: Some(f) } => {
                            (datumesh_core::Answer::not_covered().with_fault(f), false)
                        }
                        _ => (datumesh_core::Answer::not_covered(), false),
                    };
                    let private = private || by_reader;
                    let ans = envelope::with_fn_hash(ans, Some(&target.bound.fn_hash));
                    let mut reply = envelope::answer_reply(&ans, Cache::Public(0));
                    self.cache_rules(&mut reply, target, a, now, private, link);
                    if target.asof().is_some() {
                        reply.cache = if private {
                            Cache::Private
                        } else {
                            Cache::Public(self.config.ttl.latest_max_age.as_secs())
                        };
                    }
                    reply
                }
                Ok(_) => envelope::error_answer_reply(ErrorCode::EvalUnavailable, Some(&target.bound.fn_hash)),
                Err(EngineError::Unlicensed { cell_id, reason }) => {
                    // Licence inheritance refuses the cell (SPEC 8.5, spec-0.4.3): `unlicensed`,
                    // no new code. Not immutable: a declaration may come later.
                    tracing::info!(target: "datumesh_http", cell_id = %cell_id, reason = reason.as_str(), "unlicensed");
                    let a = envelope::with_fn_hash(datumesh_core::Answer::unlicensed(), Some(&target.bound.fn_hash));
                    let cache =
                        if private { Cache::Private } else { Cache::Public(self.config.ttl.latest_max_age.as_secs()) };
                    envelope::answer_reply(&a, cache)
                }
                Err(EngineError::Cycle { path }) => {
                    return self.cycle_reply(&path, Some(a), Some(&target.bound.fn_hash))
                }
                Err(e) => {
                    let (bad, code) = engine_code(&e);
                    tracing::info!(target: "datumesh_http", error = %e, code = code.as_str(), "engine");
                    if let Some(e) = foreign_failure(&e) {
                        return self.unavailable(target, e, principal);
                    }
                    if bad {
                        envelope::bad_request_reply(code)
                    } else if matches!(e, EngineError::InputUnavailable { .. }) {
                        // A store that did not answer in time (the barrier's included): 503, never cached, and no
                        // stale answer in its place (second review B3).
                        envelope::error_answer_reply(code, Some(&target.bound.fn_hash))
                    } else if code == ErrorCode::InputUnavailable {
                        self.unavailable(target, ForeignError { code, detail: e.to_string() }, principal)
                    } else {
                        envelope::error_answer_reply(code, Some(&target.bound.fn_hash))
                    }
                }
            };
        }
    }

    /// Whether a named asof's answer from a local stored cell differs from the store's version as of that
    /// asof (read after the engine's barrier). Only such answers can be stale: a computed cell's answer is
    /// the engine's own, and a request with no asof is current.
    fn named_stale(&self, target: &Target, r: &Result<Answer, EngineError>) -> bool {
        let Some(t) = target.asof() else { return false };
        if target.bound.descriptor.lang != "stored" || self.foreign.is_foreign(&target.cell.ns) {
            return false;
        }
        let Ok(Answer::Receipt(bytes)) = r else { return false };
        let Some(info) = self.receipt_info(bytes) else { return false };
        match self.store.version_asof(&target.cell.id(), t) {
            Ok(Some(v)) => v.receipt_hash != info.hash,
            Ok(None) | Err(_) => true,
        }
    }

    fn cache_rules(&self, reply: &mut Reply, target: &Target, a: &str, now: &str, private: bool, link: bool) {
        let latest = self.config.ttl.latest_max_age.as_secs();
        reply.cache = if private {
            Cache::Private
        } else {
            match target.asof() {
                Some(x) if x <= now => Cache::Immutable,
                Some(_) => Cache::Public(latest),
                None => Cache::Public(latest),
            }
        };
        if link && target.asof().is_none() {
            reply.canonical = Some(format!("{}/cell/{}", self.config.origin(), target.rest_asof(a)));
        }
    }

    /// The answer when something the mesh depends on failed: `stale` with the last receipt
    /// it served for the cell, or held for it before it was started, when it has one that answers the request;
    /// else `error`.
    fn unavailable(&self, target: &Target, e: ForeignError, principal: Option<&Principal>) -> Reply {
        // The other mesh was reached, and says that its cell stopped: that is the answer, never the last receipt (15.12).
        if let Some(said) = crate::foreign::take_stopped() {
            let a = datumesh_core::Answer::stopped(self.told_to(said, principal).0);
            return envelope::answer_reply(&envelope::with_fn_hash(a, Some(&target.bound.fn_hash)), Cache::NoStore);
        }
        tracing::info!(target: "datumesh_http", code = e.code.as_str(), detail = %e.detail, "unavailable");
        // A suspended namespace (9.9, 5.5): the import is refused, so `not_covered` with its error,
        // and not the last receipt served (a cell served before is served as before, not imported).
        if e.code == crate::foreign::NAMESPACE_SUSPENDED {
            if let Ok(a) = datumesh_core::Answer::not_covered().with_error(ErrorCode::NamespaceSuspended) {
                return envelope::answer_reply(&envelope::with_fn_hash(a, Some(&target.bound.fn_hash)), Cache::NoStore);
            }
        }
        let served = {
            let lg = self.last_good.lock().unwrap_or_else(|p| p.into_inner());
            lg.get(&last_good_key(target))
                .filter(|g| target.asof().is_none_or(|a| g.info.asof.as_str() <= a))
                .map(|g| (g.info.clone(), g.at.elapsed().as_secs()))
        };
        // A mesh started again has served nothing yet: what it held before is as old as the store can say.
        let last = served.or_else(|| {
            let asof = target.asof().map_or_else(|| self.now(), str::to_string);
            let (receipt, age) = self.foreign.held_before(target.cell_id(), &asof)?;
            Some((self.receipt_info(&receipt)?, age))
        });
        if let Some((info, age)) = last {
            let a = datumesh_core::Answer::stale(info.parsed.clone(), info.trust, age);
            let a = envelope::with_fn_hash(a, Some(&info.parsed.cell().fn_hash));
            return envelope::answer_reply(&a, Cache::NoStore);
        }
        if let Some(d) = e.foreign_detail() {
            let a = envelope::with_fn_hash(datumesh_core::Answer::foreign_unavailable(d), Some(&target.bound.fn_hash));
            return envelope::answer_reply(&a, Cache::NoStore);
        }
        envelope::error_answer_reply(e.code, Some(&target.bound.fn_hash))
    }

    /// The keys to verify `receipt` with: the documents of its signer and of the signers of
    /// its inputs and slice members held in the store, from the cache or the store's
    /// namespace records.
    pub(crate) fn keys_for_receipt(&self, receipt: &[u8]) -> Keys {
        let mut hosts = std::collections::BTreeSet::new();
        // The receipt's own asof is the rebuild's, for a past read's members (G6).
        let asof = datumesh_core::Receipt::from_json(receipt).ok().map(|r| r.asof().to_string());
        let deadline = std::time::Instant::now() + self.config.budget;
        if let Ok(v) = json::parse(receipt) {
            if let Some(h) = v.get("computed_by").and_then(Value::as_str) {
                hosts.insert(h.split('#').next().unwrap_or("").to_string());
            }
            if let Some(Value::Array(ins)) = v.get("inputs") {
                let mut members = Vec::new();
                for i in ins.iter().filter_map(Value::as_str).take(10_000) {
                    if i.starts_with("slice:") {
                        if let Some(m) = crate::manifest_route::members_for_reader(
                            &*self.store,
                            &self.engine,
                            Some(&self.metrics),
                            i,
                            asof.as_deref(),
                            deadline,
                        ) {
                            members.extend(m.members().iter().take(10_000).cloned());
                        }
                    } else {
                        members.push(i.to_string());
                    }
                }
                for h in members.iter().take(20_000) {
                    if let Some(r) = self.store.receipt(h).and_then(|b| Receipt::from_json(&b).ok()) {
                        hosts.insert(r.signer_host().to_string());
                    }
                }
            }
        }
        let mut keys = Keys::new();
        for h in hosts {
            if let Some(r) = self.keys.result(&h) {
                keys.insert_result(&h, r);
            } else if let Some(doc) = self.key_doc(&h) {
                keys.insert(doc);
            }
        }
        keys
    }

    /// A host's key document: the cache's, else the store's namespace record.
    fn key_doc(&self, host: &str) -> Option<KeyDoc> {
        if let Some((d, _, _)) = self.keys.get(host) {
            return Some(d);
        }
        let ns = self.store.namespace(host).ok()??;
        keys_from_response(host, 200, Some(&ns.keydoc)).ok()
    }
}

fn verified(r: datumesh_core::VerifyResult) -> Verified {
    let s = |v: Option<&str>| v.map(|x| Value::String(x.to_string())).unwrap_or(Value::Null);
    let body = Value::Object(vec![
        ("blob_checked".into(), Value::Bool(r.blob_checked)),
        ("code".into(), s(r.code.map(|c| c.as_str()))),
        ("computed_by".into(), s(r.computed_by.as_deref())),
        ("detail".into(), Value::String(r.detail.clone())),
        ("hash".into(), s(r.hash.as_deref())),
        ("level".into(), s(r.level.map(|l| l.as_str()))),
        ("ok".into(), Value::Bool(r.ok)),
        ("path".into(), Value::String(r.path.clone())),
    ]);
    Verified { body: body.to_jcs() }
}

/// What `POST /verify` reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    /// The result as JSON (`ok`, `level`, `code`, `hash`, `computed_by`, `path`, `detail`).
    pub body: Vec<u8>,
}

impl Mesh {
    /// A builder for a mesh on `store` with `config`.
    pub fn builder(config: Config, store: Arc<dyn Store + Send + Sync>) -> MeshBuilder {
        MeshBuilder {
            config,
            store,
            key: None,
            key_file: None,
            runtimes: Vec::new(),
            formula: true,
            clock: Arc::new(SystemClock),
            fuel: None,
            licence: None,
            memo_capacity: None,
            cache_megabytes: None,
            keep_at_limit: false,
            others: None,
        }
    }

    /// The configuration.
    pub fn config(&self) -> &Config {
        &self.inner.config
    }

    /// The engine.
    pub fn engine(&self) -> &Arc<Engine> {
        &self.inner.engine
    }

    /// Forgets every memoised answer (the engine's memo and the mesh's), for a process that
    /// wrote versions without telling the mesh.
    pub fn clear_memo(&self) {
        self.inner.engine.clear_memo();
        self.inner.latest.clear();
    }

    /// The cross-mesh resolver.
    pub fn foreign(&self) -> &Foreign {
        &self.inner.foreign
    }

    /// The store.
    pub fn store(&self) -> &Arc<dyn Store + Send + Sync> {
        &self.inner.store
    }

    /// The key documents the mesh holds for other hosts (fetched, or inserted here): what
    /// `POST /verify` verifies with, besides the store's namespace records.
    pub fn keys(&self) -> &KeyCache {
        &self.inner.keys
    }

    /// Tells the engine that a stored version was added for `cell_id` outside the mesh.
    pub fn stored_version_added(&self, cell_id: &str) {
        self.inner.version_added(cell_id);
    }

    /// The envelope for `rest` (a call or a cell URI's rest, query included, as received at
    /// `/cell/`), for `principal`. Blocking, and without a budget: what a `/cell` request
    /// gets when it finishes within its budget, or its job's result.
    pub fn cell(&self, rest: &str, principal: Option<&Principal>) -> Reply {
        let now = self.inner.now();
        self.inner.answer(rest, principal, &*self.inner, &now, &mut |_| {})
    }

    /// The envelopes of a batch, in order (blocking, no budget).
    pub fn cells(&self, rests: &[String], principal: Option<&Principal>) -> Vec<Reply> {
        let now = self.inner.now();
        let memo = Memo::new(&self.inner);
        rests.iter().map(|r| self.inner.answer(r, principal, &memo, &now, &mut |_| {})).collect()
    }

    /// Resolves a request to its cell, as `/cell` does (or to its slice, with `slice`).
    pub fn resolve(&self, rest: &str, slice: bool) -> Result<Arc<Target>, Rejection> {
        let now = self.inner.now();
        call::resolve(rest, &now, &self.inner.config.aliases, &*self.inner, slice)
    }

    /// The describe answer (SPEC 16.8, 9.6) for `id`: a class name, an object's key encoding, an
    /// object id, a cell id or a short id (12 hex digits). A class or an object: the body is a
    /// `describe-class` or `describe-object` document, `200`; an id the mesh does not know, `404`;
    /// a short id naming more than one object or cell the mesh knows, `400` with
    /// `E_SHORT_ID_AMBIGUOUS`. A class hash is not an id (9.6). Blocking. Since 0.2.2.
    pub fn describe(&self, id: &str) -> Reply {
        self.inner.describe(id)
    }

    /// `POST /whatif` (5.9): the scenario answer to the request's body (see [`crate::scenario`]).
    /// With how many cells the scenario of one `cell` gives a value that are not recorded.
    pub(crate) fn whatif(&self, body: &[u8], principal: Option<&Principal>) -> (Reply, usize) {
        let mut not_recorded = 0;
        (self.inner.whatif(body, principal, &mut not_recorded), not_recorded)
    }

    /// `POST /x/calc` (Build 2 Part 3, `calc`): see [`crate::calc`].
    pub(crate) fn calc(&self, body: &[u8], principal: Option<&Principal>) -> Reply {
        self.inner.calc(body, principal)
    }

    /// Verifies a receipt (SPEC 10.1) with the mesh's keys; at level `recomputed` with the
    /// engine as the resolver unless `signed_only`; `blob` is content for step 7.7.
    pub fn verify(&self, receipt: &[u8], signed_only: bool, blob: Option<&[u8]>) -> Verified {
        let keys = self.inner.keys_for_receipt(receipt);
        // The engine resolves the receipt's slices as of the receipt's own asof (G6, G10).
        let asof = datumesh_core::Receipt::from_json(receipt).ok().map(|r| r.asof().to_string());
        let resolver = asof.as_deref().map(|a| self.inner.engine.resolver_for(a));
        let resolver: Option<&dyn datumesh_core::Resolver> =
            if signed_only { None } else { resolver.as_ref().map(|r| r as &dyn datumesh_core::Resolver) };
        verified(verify(receipt, &keys, resolver, blob))
    }

    /// Verifies a receipt with the mesh's keys and what the caller offers for step 7: a
    /// `recompute` object as SPEC 11 describes it (`descriptor`, `inputs`, `manifests`,
    /// `lineage`, `value`), the core's `MapResolver` over it. Without one, steps 1-6 only.
    pub fn verify_offered(&self, receipt: &[u8], recompute: Option<&Value>, blob: Option<&[u8]>) -> Verified {
        let mut keys = self.inner.keys_for_receipt(receipt);
        // The signers of the receipts offered for step 7 too.
        let mut hosts = std::collections::BTreeSet::new();
        for (_, r) in recompute.and_then(|rc| rc.get("inputs")).and_then(Value::as_object).unwrap_or(&[]) {
            if let Some(h) = r
                .as_str()
                .and_then(|t| json::parse(t.as_bytes()).ok())
                .and_then(|v| v.get("computed_by").and_then(Value::as_str).map(str::to_string))
            {
                hosts.insert(h.split('#').next().unwrap_or("").to_string());
            }
        }
        for h in hosts {
            if let Some(r) = self.inner.keys.result(&h) {
                keys.insert_result(&h, r);
            } else if let Some(doc) = self.inner.key_doc(&h) {
                keys.insert(doc);
            }
        }
        let Some(rc) = recompute else {
            return verified(verify(receipt, &keys, None, blob));
        };
        let mut m = datumesh_core::MapResolver::new();
        let cell = json::parse(receipt).ok().and_then(|r| r.get("cell").cloned());
        if let (Some(d), Some(h)) =
            (rc.get("descriptor"), cell.as_ref().and_then(|c| c.get("fn_hash")).and_then(Value::as_str))
        {
            m.insert_descriptor(h, d.to_jcs());
        }
        for (h, r) in rc.get("inputs").and_then(Value::as_object).unwrap_or(&[]) {
            m.insert_receipt(h.as_str(), r.as_str().unwrap_or("").as_bytes());
        }
        for (e, t) in rc.get("manifests").and_then(Value::as_object).unwrap_or(&[]) {
            m.insert_manifest(e.as_str(), t.as_str().unwrap_or("").as_bytes());
        }
        let value = rc.get("value").and_then(|v| datumesh_core::Scalar::from_json(&v.to_jcs()).ok());
        if let (Some(value), Some(c)) = (value, cell.as_ref().and_then(|c| datumesh_core::Cell::from_value(c).ok())) {
            m.insert_value(c.id(), value);
            if let Some(Value::Array(l)) = rc.get("lineage") {
                m.insert_lineage(c.id(), l.iter().filter_map(Value::as_str));
            }
        }
        verified(verify(receipt, &keys, Some(&m), blob))
    }

    /// The mesh document (SPEC 9.6) this mesh serves: its URLs on the base URL when one is
    /// set ([`Config::base_url`]), else on `https://<host>`.
    pub fn mesh_document(&self) -> Vec<u8> {
        let o = self.inner.config.mesh_document_base();
        let mut ep: BTreeMap<&str, String> = [
            ("blob", format!("{o}/blob/{{sha256}}")),
            ("cell", format!("{o}/cell/{{cell}}")),
            ("cells", format!("{o}/cells")),
            ("x_bundles", format!("{o}/bundles")),
            ("x_calc", format!("{o}/x/calc")),
            ("x_interval", format!("{o}/x/interval/{{function}}")),
            ("describe", format!("{o}/describe/{{id}}")),
            ("descriptor", format!("{o}/descriptor/{{hash}}")),
            ("explain", format!("{o}/explain/{{cell}}")),
            ("find", format!("{o}/find")),
            ("jobs", format!("{o}/jobs/{{job}}")),
            ("manifest", format!("{o}/manifest/{{slice_id}}/{{members_hash}}")),
            ("receipt", format!("{o}/receipt/{{hash}}")),
            ("slice", format!("{o}/slice/{{cell}}")),
            ("verify", format!("{o}/verify")),
            ("whatif", format!("{o}/whatif")),
            ("versions", format!("{o}/versions/{{cell}}")),
        ]
        .into_iter()
        .collect();
        if self.inner.config.key_names {
            ep.insert("x_keys", format!("{o}/x/keys"));
        }
        Value::Object(vec![
            ("bindings".into(), Value::String(format!("{o}/bindings"))),
            (
                "endpoints".into(),
                Value::Object(ep.into_iter().map(|(k, v)| (k.to_string(), Value::String(v))).collect()),
            ),
            ("host".into(), Value::String(self.inner.config.host.clone())),
            ("proto".into(), Value::String("datumesh/1".into())),
            // Which rule its what-ifs follow (5.9, provisional): a change is in every list a changed cell belongs to.
            ("whatif_rule".into(), Value::String("as_if_recorded".into())),
        ])
        .to_jcs()
    }

    /// The key document this mesh serves: the store's namespace record for its host.
    pub fn key_document(&self) -> Option<Vec<u8>> {
        self.inner.store.namespace(&self.inner.config.host).ok().flatten().map(|n| n.keydoc)
    }

    /// The Prometheus text of `/metrics`.
    pub fn metrics(&self) -> String {
        crate::http::metrics_text(&self.inner, self.inner.store.listing_count().ok())
    }

    /// The number of requests counted for a route template (e.g. `/cell/{cell}`).
    pub fn requests_of(&self, route: &str) -> u64 {
        self.inner.metrics.requests_of(route)
    }

    /// The host of a function name (its first segment).
    pub fn host_of(name: &str) -> &str {
        host_of(name)
    }

    /// How long the mesh has run.
    pub fn uptime(&self) -> Duration {
        self.inner.started.elapsed()
    }
}

impl Inner {
    /// The class `name` is bound to as of `asof`, with its flattened descriptor (not noted for the
    /// describe index: see [`Bindings::class`]).
    pub(crate) fn class_binding(&self, name: &str, asof: &str) -> Result<Option<Arc<call::BoundClass>>, ErrorCode> {
        let store_failed = |e: datumesh_store::Error| {
            tracing::warn!(target: "datumesh_http", error = %e, "resolve_class_binding");
            ErrorCode::InputUnavailable
        };
        let Some(b) = self.store.resolve_class_binding(name, asof).map_err(store_failed)? else { return Ok(None) };
        let Some(bytes) = self.store.class(&b.class_hash).map_err(store_failed)? else {
            return Err(ErrorCode::InputUnavailable);
        };
        let d = datumesh_core::ClassDescriptor::from_json(&bytes).map_err(|_| ErrorCode::InputUnavailable)?;
        Ok(Some(Arc::new(call::BoundClass { class_hash: b.class_hash, since: b.tx, descriptor: Arc::new(d) })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A batch's chunks start together and ask for the same names: one store round trip per
    /// name and asof for the whole batch, not one per chunk.
    #[test]
    fn a_batch_looks_each_binding_up_once() {
        let seen = Seen::default();
        let lookups = AtomicUsize::new(0);
        let start = std::sync::Barrier::new(6);
        let look = || {
            lookups.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(50));
            Ok(None)
        };
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| {
                    start.wait();
                    assert!(matches!(seen.lookup("a.example/f", "2026-01-01T00:00:00Z", look), Ok(None)));
                });
            }
        });
        assert_eq!(lookups.load(Ordering::SeqCst), 1, "one lookup for six chunks");
        // Found: no lookup.
        assert!(matches!(seen.lookup("a.example/f", "2026-01-01T00:00:00Z", look), Ok(None)));
        assert_eq!(lookups.load(Ordering::SeqCst), 1);
        // Another asof, another name: looked up.
        assert!(matches!(seen.lookup("a.example/f", "2026-01-02T00:00:00Z", look), Ok(None)));
        assert!(matches!(seen.lookup("a.example/g", "2026-01-01T00:00:00Z", look), Ok(None)));
        assert_eq!(lookups.load(Ordering::SeqCst), 3);
        // A failed lookup is not kept.
        let fail = || Err(ErrorCode::InputUnavailable);
        assert!(matches!(seen.lookup("a.example/h", "2026-01-01T00:00:00Z", fail), Err(ErrorCode::InputUnavailable)));
        assert!(matches!(seen.lookup("a.example/h", "2026-01-01T00:00:00Z", look), Ok(None)));
        assert_eq!(lookups.load(Ordering::SeqCst), 4);
    }
}
