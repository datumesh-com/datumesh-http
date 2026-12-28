//! Cross-mesh resolution (SPEC 9.6, 9.7), minimal form: names under hosts this mesh does not
//! own.
//!
//! # How the engine sees foreign names
//!
//! The engine reads only its store, and the store holds only what verified on the way in. So
//! foreign records are **imported into the store before the engine reads them**, through a
//! read-through layer around every runtime ([`CrossMesh`]): when a function reads a name under
//! a host this mesh does not own, the layer first
//!
//! 1. resolves that host (its key document and its mesh document, `resolve_mesh`, cached),
//! 2. brings the name's bindings up to date from the host's bindings resource (9.7): the
//!    binding answering now and, walking back by `since`, every earlier one the store lacks,
//!    each with its descriptor (fetched by hash, checked by `put_descriptor`), appended with
//!    `bind_name` in order;
//! 3. for a **stored** function, brings the cell's versions up to date: from the host's
//!    versions endpoint (9.8) when its mesh document lists one, every version the store lacks,
//!    each receipt fetched by hash and checked; otherwise the host's envelope for the cell
//!    now, then, walking back (as of just before each receipt's start), every earlier version
//!    the store lacks. Everything is fetched and checked by the store-less
//!    [`crate::client::Client`] (envelopes against the request, signatures against the
//!    signer's key document, fetched from the signer's own host); each receipt is then stored
//!    with `put_receipt` (which verifies it again against the key document stored for its
//!    signer) and `put_version`, oldest first.
//!
//! A foreign function that is not stored (a formula on the other mesh) is evaluated by this
//! mesh from its descriptor and its inputs, which are imported the same way: its value is
//! recomputed, never taken on trust.
//!
//! Versions and bindings are append-only in the store, in transaction order; importing the
//! full history back to the first version (or binding) the store lacks keeps them so, so the
//! store answers every asof as the other mesh would. A history that does not extend what the
//! store holds (the other mesh rewrote it) is refused with `E_INPUT_UNAVAILABLE`.
//!
//! A mesh started again over its store has none of its confirmations in memory: a cell then counts as confirmed when the store
//! recorded its latest version, which is not later than it was. A confirmation that found nothing new is recorded nowhere.
//!
//! # The instant of a question that fetches
//!
//! A question that names no asof is answered as of its arrival (guard patch, G10). One instant for all its reads, and one the
//! clock read before the store's barrier, so that no version recorded at or before it is missed. But what the question itself
//! fetches is recorded after it. So `Foreign::whole` asks the whole question again as of the clock's now, when a version it had
//! to look at came in since; the rest of the rule stands, for the new instant is read before the barrier too.
//!
//! Answers for asofs at or before the last confirmation never change; answers about "now"
//! are confirmed again after [`Ttls::current`](crate::config::Ttls) (bindings after
//! `Ttls::binding`). The memo is kept honest by [`Foreign::take_invalidated`]: every cell
//! whose versions grew is reported to the engine (`stored_version_added`) after the request.
//!
//! # Caches and lifetimes
//!
//! | What | Where | Lifetime |
//! |---|---|---|
//! | key documents | memory ([`KeyCache`]) and the store's namespace record | 300 s; a key id the cached document lacks refetches it at once (at most every 10 s) |
//! | mesh documents | memory | 300 s |
//! | a name's bindings | the store | confirmed again after 60 s |
//! | a cell's versions | the store | confirmed again after 60 s, for requests about now |
//! | descriptors, receipts | the store | forever: content-addressed |
//!
//! Not in 0.1.x: slices over foreign functions (`E_INPUT_UNAVAILABLE`: the store would hold
//! only the members read so far), cells of a foreign name's earlier bindings that were never
//! imported while current, and `pending` answers from the other mesh (`E_INPUT_UNAVAILABLE`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use datumesh_core::{
    format_uri, keys_from_response, Args, Cell, CellRef, Checks, Error as CoreError, ErrorCode, Fault,
    FunctionDescriptor, KeyDoc, MeshDoc, Receipt, Request, Resolver, Scalar, Slice, Stopped,
};
use datumesh_engine::{
    Budget, Clock, Engine, EvalError, FnBinding, Input, Inputs, KeySet, Member, Runtime, SlicePattern, Stopping,
};
use datumesh_store::{ChangeMarker, MemberSet, Store};

use crate::checks::{class_of, ClassesThere, OtherMeshes, Unsaid};
use crate::client::{Client, ClientConfig};
use crate::config::Config;

/// A fetched version: the receipt bytes and the parsed receipt.
type Version = (Vec<u8>, Box<Receipt>);

/// The code of a cross-mesh import the store refused because the namespace is suspended
/// (`datumesh_store::Error::NamespaceSuspended`: a write refusal, not a failure to reach the
/// other mesh). It is `not_covered` with this `error` (9.9, 5.5), never an `error` envelope
/// (since 0.2.2, spec-0.5.0).
pub(crate) const NAMESPACE_SUSPENDED: ErrorCode = ErrorCode::NamespaceSuspended;

/// A store's refusal of an import `op` as a cross-mesh failure: a suspended namespace is
/// [`NAMESPACE_SUSPENDED`], anything else `E_INPUT_UNAVAILABLE`.
fn store_refusal(op: &str, e: datumesh_store::Error) -> ForeignError {
    let code = match e {
        datumesh_store::Error::NamespaceSuspended { .. } => NAMESPACE_SUSPENDED,
        _ => ErrorCode::InputUnavailable,
    };
    ForeignError::new(code, format!("{op}: {e}"))
}

/// The most versions or bindings one walk imports.
const MAX_WALK: usize = 10_000;

/// The latest instant: the store's latest binding or version is the one answering then.
const END: &str = "9999-12-31T23:59:59.999999Z";

/// Key documents this mesh has fetched or been given, by host: each the result of
/// interpreting a retrieval (SPEC 9.3), a failure included.
#[derive(Default)]
pub struct KeyCache {
    #[allow(clippy::type_complexity)]
    docs: Mutex<HashMap<String, (Result<KeyDoc, CoreError>, Vec<u8>, Instant)>>,
}

impl std::fmt::Debug for KeyCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyCache").field("hosts", &self.docs.lock().map(|d| d.len()).unwrap_or(0)).finish()
    }
}

impl KeyCache {
    /// Adds (or replaces) `host`'s key document, checked as a 200 response for that host;
    /// a document that fails the check is not added.
    pub fn insert(&self, host: &str, doc: &[u8]) -> Result<(), CoreError> {
        let kd = keys_from_response(host, 200, Some(doc))?;
        self.docs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(host.to_string(), (Ok(kd), doc.to_vec(), Instant::now()));
        Ok(())
    }

    /// Records what retrieving `host`'s key document gave (status and body, as SPEC 9.3
    /// interprets them): a document, or the failure (`E_KEY_UNAVAILABLE`, `E_KEY_DOC`).
    pub fn insert_response(&self, host: &str, status: u16, body: Option<&[u8]>) {
        let r = keys_from_response(host, status, body);
        self.docs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(host.to_string(), (r, body.unwrap_or_default().to_vec(), Instant::now()));
    }

    /// `host`'s document, its bytes and when it was fetched.
    pub fn get(&self, host: &str) -> Option<(KeyDoc, Vec<u8>, Instant)> {
        match self.docs.lock().unwrap_or_else(|p| p.into_inner()).get(host) {
            Some((Ok(d), b, at)) => Some((d.clone(), b.clone(), *at)),
            _ => None,
        }
    }

    /// What is recorded for `host`: its document or the failure.
    pub fn result(&self, host: &str) -> Option<Result<KeyDoc, CoreError>> {
        self.docs.lock().unwrap_or_else(|p| p.into_inner()).get(host).map(|(r, _, _)| r.clone())
    }

    /// Forgets `host`'s document.
    pub fn remove(&self, host: &str) {
        self.docs.lock().unwrap_or_else(|p| p.into_inner()).remove(host);
    }
}

/// The content of a hosted namespace's marker (see `Foreign::host`).
pub(crate) fn hosted_marker(host: &str) -> Vec<u8> {
    format!("datumesh hosted namespace 1\n{host}\n").into_bytes()
}

/// A failure of cross-mesh resolution: the client's error (its code is the `error`
/// envelope's).
pub type ForeignError = crate::client::ClientError;

impl ForeignError {
    /// As an evaluation error (the engine reports it as `EngineError::Invalid`, which the
    /// mesh answers `error` with this code).
    pub(crate) fn eval(self) -> EvalError {
        EvalError::InvalidInput(CoreError::new(self.code, "$", format!("cross-mesh: {}", self.detail)))
    }
}

/// Percent-encodes a value as SPEC 5.1 says (literal characters as themselves).
pub fn pct(s: &str) -> String {
    crate::client::pct(s)
}

/// One microsecond before `t`.
fn before(t: &str) -> Option<String> {
    let us = datumesh_formula::calendar::parse_instant(t)?;
    datumesh_formula::calendar::instant_text(us - 1)
}

/// How many microseconds before `now` the instant `t` is; negative when it is later.
fn since(t: &str, now: &str) -> Option<i64> {
    let at = datumesh_formula::calendar::parse_instant;
    Some(at(now)? - at(t)?)
}

/// The host of a function name or namespace: its first segment.
pub fn host_of(name: &str) -> &str {
    name.split('/').next().unwrap_or(name)
}

struct Confirmed {
    at: Instant,
    /// The mesh's clock reading then: answers as of it or earlier never change.
    instant: String,
    /// The clock's reading once the last versions that came in from there were recorded, if any did.
    came: Option<String>,
}

/// The most times one question is asked. Each time brings at least one cell it had not had before.
const ROUNDS: usize = 100;

/// How far after a question's instant [`Foreign::look_ahead`] looks, in microseconds: past all that is being recorded.
const AHEAD: i64 = 3_600_000_000;

/// The question being answered on this thread, when it names no asof.
struct Asked {
    /// The instant it is answered as of.
    at: String,
    /// The foreign cells it met whose versions came in after that instant or an earlier one of its.
    brought: HashSet<String>,
    /// Whether one was met for the first time this time, and whether one was not held at all before.
    again: bool,
    new: bool,
    /// What other meshes said of the checks of a cell as of an instant (empty: their now), asked once for the question.
    said: Said,
}

/// See [`Asked::said`].
type Said = HashMap<(String, String), Option<Checks>>;

/// What another mesh said before in the question on this thread of the checks at `key`, a cell and an instant.
pub(crate) fn said_before(key: &(String, String)) -> Option<Option<Checks>> {
    ASKED.with(|a| a.borrow().as_ref().and_then(|asked| asked.said.get(key).cloned()))
}

/// Keeps what another mesh said, for when the question on this thread is asked again.
pub(crate) fn keep_said(key: (String, String), said: &Option<Checks>) {
    ASKED.with(|a| {
        if let Some(asked) = a.borrow_mut().as_mut() {
            asked.said.insert(key, said.clone());
        }
    });
}

/// The foreign stored cells an answer rests on, as [`Foreign::foreign_deps`] found them, and what says that they are
/// still those.
#[derive(Clone)]
struct Deps {
    cells: Arc<Vec<Cell>>,
    /// The store's change marker before they were looked for, with no writer open: with the same one, nothing was
    /// written since.
    marker: Option<ChangeMarker>,
    /// The store's order number horizon then (0: not known).
    seq: i64,
}

/// What an answer's lineage gives now (see [`Foreign::reads_now`]).
struct Reads {
    entries: Vec<String>,
    /// Whether they are known to be what the figure reads now; else they are what its receipt cites.
    sure: bool,
}

thread_local! {
    /// The last failure to bring a foreign read up to date on this thread: an evaluation asked through
    /// [`Resolver::evaluation`] says only that it failed.
    static FAILED: RefCell<Option<ForeignError>> = const { RefCell::new(None) };
}

thread_local! {
    /// See [`Asked`]: an evaluation runs on the thread of its question.
    static ASKED: RefCell<Option<Asked>> = const { RefCell::new(None) };
}

/// Notes that versions of the foreign cell `id` came in by `came`; `new`: none was held before.
fn note_came(id: &str, came: &str, new: bool) {
    ASKED.with(|a| {
        if let Some(asked) = a.borrow_mut().as_mut().filter(|asked| came > asked.at.as_str()) {
            if asked.brought.insert(id.to_string()) {
                asked.again = true;
                asked.new |= new;
                if !new {
                    // Something changed there: what was said of checks may be of the figures before.
                    asked.said.clear();
                }
            }
        }
    });
}

/// Whether the question on this thread is to be asked again as a whole: its answer as of this instant is not given.
pub(crate) fn asks_again() -> bool {
    ASKED.with(|a| a.borrow().as_ref().is_some_and(|asked| asked.again))
}

thread_local! {
    /// What the other mesh said, when [`Foreign::ensure_cell`] last failed on this thread because its cell stopped (SPEC 9.6,
    /// 15.12): a stop is an answer, and [`ForeignError`] has no member for it.
    static STOPPED: RefCell<Option<Stopped>> = const { RefCell::new(None) };
}

/// The stop another mesh answered, if the failure at hand on this thread was one (taken: given once).
pub(crate) fn take_stopped() -> Option<Stopped> {
    STOPPED.with(|s| s.borrow_mut().take())
}

/// The refusal of a list of another mesh's recorded function: which cells it has is known to that mesh alone.
pub(crate) fn list_refused(fn_name: &str) -> ForeignError {
    ForeignError::unavailable(format!("{fn_name}: slices of foreign stored functions are not read in 0.1.0"))
}

/// Notes a failure of a foreign read ([`FAILED`]) and gives it as an evaluation error.
fn noted(e: ForeignError) -> EvalError {
    FAILED.with(|f| *f.borrow_mut() = Some(e.clone()));
    e.eval()
}

/// The cross-mesh resolver of a mesh: the [`Client`]'s fetches and checks, then the import
/// into the store.
pub struct Foreign {
    store: Arc<dyn Store + Send + Sync>,
    client: Client,
    clock: Arc<dyn Clock>,
    /// The clock's reading when this mesh was started.
    started: String,
    owned: Vec<String>,
    /// The listed hosts (`DATUMESH_LISTED_MESHES`): their names are described from their listings, never resolved across
    /// meshes (CONTRACT-http-listing L6, B1).
    listed: Vec<String>,
    enabled: bool,
    ttl_binding: Duration,
    ttl_current: Duration,
    names: Mutex<HashMap<String, Confirmed>>,
    cells: Mutex<HashMap<String, Confirmed>>,
    invalidated: Mutex<Vec<String>>,
    /// Whether `invalidated` may be non-empty, and whether any cell was imported (checked
    /// without a lock on every answer).
    dirty: std::sync::atomic::AtomicBool,
    any: std::sync::atomic::AtomicBool,
    deps: Mutex<HashMap<String, Deps>>,
    /// The other meshes' classes whose checks were asked for (16.10), each kept as long as a binding is.
    classes: ClassesThere,
    /// The mesh's engine, once built (G6: a slice's members are rebuilt for `foreign_deps`); weak, as
    /// the engine holds this runtime.
    engine: std::sync::OnceLock<std::sync::Weak<datumesh_engine::Engine>>,
    /// The time budget of a rebuild (`DATUMESH_BUDGET_MS`).
    budget: Duration,
    /// The namespaces this mesh hosts that it has seen (a hosted namespace never becomes foreign again).
    hosted: Mutex<std::collections::HashSet<String>>,
    /// Counters for /metrics.
    pub(crate) fetches: std::sync::atomic::AtomicU64,
    pub(crate) failures: std::sync::atomic::AtomicU64,
    pub(crate) imported: std::sync::atomic::AtomicU64,
}

impl std::fmt::Debug for Foreign {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Foreign").field("owned", &self.owned).field("enabled", &self.enabled).finish_non_exhaustive()
    }
}

enum Fetched {
    Receipt(Vec<u8>, Box<Receipt>),
    NotCovered,
    /// The other mesh's cell stopped.
    Stopped(Stopped),
}

impl Foreign {
    pub(crate) fn new(
        config: &Config,
        store: Arc<dyn Store + Send + Sync>,
        keys: Arc<KeyCache>,
        clock: Arc<dyn Clock>,
    ) -> Foreign {
        let cc = ClientConfig {
            peers: config.peers.clone(),
            allowed: config.cross_mesh_hosts.clone(),
            timeout: config.peer_timeout,
            key_ttl: config.ttl.key_doc,
            key_refetch: config.ttl.key_refetch,
            mesh_ttl: config.ttl.mesh_doc,
        };
        let foreign = Foreign {
            engine: std::sync::OnceLock::new(),
            budget: config.budget,
            store,
            client: Client::with_keys(cc, keys),
            started: clock.now(),
            clock,
            owned: config.namespaces.clone(),
            listed: config.listed_meshes.clone(),
            enabled: config.cross_mesh,
            ttl_binding: config.ttl.binding,
            ttl_current: config.ttl.current,
            names: Mutex::new(HashMap::new()),
            cells: Mutex::new(HashMap::new()),
            invalidated: Mutex::new(Vec::new()),
            dirty: Default::default(),
            any: Default::default(),
            deps: Mutex::new(HashMap::new()),
            classes: ClassesThere::new(config.ttl.binding),
            hosted: Mutex::new(Default::default()),
            fetches: Default::default(),
            failures: Default::default(),
            imported: Default::default(),
        };
        // A mesh started again over its store may hold cells of other meshes from before: what it imports puts their
        // host's key document in the store.
        let holds = foreign.enabled
            && foreign.store.namespaces().map_or(true, |all| all.iter().any(|n| foreign.is_foreign(&n.host)));
        foreign.any.store(holds, std::sync::atomic::Ordering::Release);
        foreign
    }

    /// The client it fetches and checks with.
    pub fn client(&self) -> &Client {
        &self.client
    }

    /// Whether `name` (a function name) is under a host this mesh does not own, and
    /// cross-mesh resolution is on (and allows that host).
    pub fn is_foreign(&self, name: &str) -> bool {
        let host = host_of(name);
        self.enabled
            && !self.owned.iter().any(|h| h == host)
            && !self.is_listed(host)
            && self.client.allowed(host)
            && !self.is_hosted(host)
    }

    /// Whether `host` is a listed mesh (its names are described from their listings here, never resolved; CONTRACT-http-listing
    /// L6, B1).
    fn is_listed(&self, host: &str) -> bool {
        self.listed.iter().any(|h| h == host)
    }

    /// The refusal of a resolution across meshes that names a listed host.
    fn refuse_listed(&self, host: &str) -> Result<(), ForeignError> {
        if self.is_listed(host) {
            return Err(ForeignError::unavailable(format!(
                "{host} is a listed mesh: its names are not resolved across meshes"
            )));
        }
        Ok(())
    }

    /// The store's record that `host` is hosted here (Build 2 Part 4, P1): a blob whose content is
    /// [`hosted_marker`], so the mark needs no table of its own. Positive answers are kept in memory.
    fn is_hosted(&self, host: &str) -> bool {
        if self.hosted.lock().unwrap_or_else(|p| p.into_inner()).contains(host) {
            return true;
        }
        let key = datumesh_core::sha256_hex(&hosted_marker(host));
        let hosted = matches!(self.store.blob(&key), Ok(Some(_)));
        if hosted {
            self.hosted.lock().unwrap_or_else(|p| p.into_inner()).insert(host.to_string());
        }
        hosted
    }

    /// Makes `host` hosted on this mesh (Build 2 Part 4, P1): its names and cells are then the store's,
    /// and this mesh never asks the publisher for them again. Called once an accepted bundle is written.
    pub(crate) fn host(&self, host: &str) -> Result<(), String> {
        self.store.put_blob(&hosted_marker(host)).map_err(|e| format!("hosted marker of {host}: {e}"))?;
        self.hosted.lock().unwrap_or_else(|p| p.into_inner()).insert(host.to_string());
        Ok(())
    }

    /// Whether any foreign cell may be held (lineage checks are skipped otherwise): one was imported, or the store had the
    /// key document of another mesh when this one started.
    pub fn any_cells(&self) -> bool {
        self.any.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Answers a question that arrived at `arrival`, as a whole and as of one instant: `ask` is given the instant, and whether the
    /// question was asked before. One that names no asof (`current`) is asked again as of the clock's now when a version of a
    /// foreign cell it met came in after its instant: fetched for it, or for another question meanwhile. Else it is asked once.
    ///
    /// A cell counts once for a question. So it ends when the other mesh changes all the time: the answer is then as of the last
    /// instant asked, with what had come in by then. `None` when [`ROUNDS`] did not suffice.
    pub(crate) fn whole<T>(&self, arrival: &str, current: bool, mut ask: impl FnMut(&str, bool) -> T) -> Option<T> {
        if !current || !self.enabled {
            ASKED.with(|a| *a.borrow_mut() = None);
            return Some(ask(arrival, false));
        }
        let mut at = arrival.to_string();
        let (mut brought, mut said) = (HashSet::new(), Said::new());
        for round in 0..ROUNDS {
            let asked = Asked { at: at.clone(), brought, again: false, new: false, said };
            ASKED.with(|a| *a.borrow_mut() = Some(asked));
            let answer = ask(&at, round > 0);
            let Some(asked) = ASKED.with(|a| a.borrow_mut().take()).filter(|asked| asked.again) else {
                return Some(answer);
            };
            let now = self.clock.now();
            if now <= at {
                return Some(answer);
            }
            at = now;
            (brought, said) = (asked.brought, asked.said);
        }
        None
    }

    /// When the question on this thread met a cell that was not held at all, its evaluation ended there, before it came to those
    /// after it: `look` evaluates once more as of an instant after all that comes in, and stores nothing, so that they are
    /// fetched together and not one each time the question is asked.
    pub(crate) fn look_ahead(&self, look: impl FnOnce(&str)) {
        let at = ASKED.with(|a| {
            a.borrow_mut().as_mut().and_then(|asked| std::mem::take(&mut asked.new).then(|| asked.at.clone()))
        });
        let ahead = at.and_then(|at| datumesh_formula::calendar::parse_instant(&at)).map(|us| us + AHEAD);
        if let Some(ahead) = ahead.and_then(datumesh_formula::calendar::instant_text) {
            look(&ahead);
            // What it met is met again by the question itself.
            take_stopped();
        }
    }

    /// Brings the bindings of a foreign `name` that is held here up to date. When its mesh cannot be reached the binding held
    /// stands, as for a cell asked by its name.
    pub(crate) fn renew_name(&self, name: &str) {
        if self.is_foreign(name) && matches!(self.store.resolve_binding(name, END), Ok(Some(_))) {
            let _ = self.ensure_name(name);
        }
    }

    /// The last confirmation of the foreign cell `id`: whether it is within the TTL, and the instant up to which its answers
    /// never change; `None` when the cell was never had from its mesh.
    ///
    /// One of before this mesh was started is known by the store's recording of the latest version alone. That instant is
    /// put back by the time a request may take, for the version was asked for before it was recorded.
    fn confirmed(&self, id: &str) -> Option<(bool, String)> {
        if let Some(c) = self.cells.lock().unwrap_or_else(|p| p.into_inner()).get(id) {
            if let Some(came) = &c.came {
                note_came(id, came, false);
            }
            return Some((c.at.elapsed() < self.ttl_current, c.instant.clone()));
        }
        if !self.any_cells() {
            return None;
        }
        let recorded = self.store.latest(id).ok()??.recorded;
        let ago = since(&recorded, &self.clock.now())?;
        if ago >= 0 {
            // Another mesh over the same store may have fetched it meanwhile.
            note_came(id, &recorded, false);
        }
        let fresh = u128::try_from(ago).is_ok_and(|ago| ago < self.ttl_current.as_micros());
        let took = i64::try_from(self.budget.as_micros()).ok()?;
        let asked = datumesh_formula::calendar::parse_instant(&recorded)? - took;
        Some((fresh, datumesh_formula::calendar::instant_text(asked)?))
    }

    /// The receipt this mesh held for the cell `id` as of `asof` before it was started, and how many seconds ago it is known to
    /// have been current: what it served then is not in its memory. The time is that of the recording, or of the signing
    /// for a computed cell; a later confirmation is recorded nowhere, so the age may be more than it was, never less.
    pub(crate) fn held_before(&self, id: &str, asof: &str) -> Option<(Vec<u8>, u64)> {
        // What this mesh had itself from the other since it was started is not from before.
        if !self.any_cells() || self.cells.lock().unwrap_or_else(|p| p.into_inner()).contains_key(id) {
            return None;
        }
        let (v, computed) = match self.store.stored_asof(id, asof).ok()? {
            Some(v) => (v, false),
            None => (self.store.computed_asof(id, asof).ok()??, true),
        };
        if v.withdrawn {
            return None;
        }
        let bytes = self.store.receipt(&v.receipt_hash)?.into_owned();
        let known = if computed { Receipt::from_json(&bytes).ok()?.issued().to_string() } else { v.recorded };
        if known >= self.started {
            return None;
        }
        let ago = since(&known, &self.clock.now())?;
        Some((bytes, u64::try_from(ago).unwrap_or(0) / 1_000_000))
    }

    /// The cells whose versions grew since the last call: the caller reports each to the
    /// engine (`stored_version_added`).
    pub fn take_invalidated(&self) -> Vec<String> {
        if !self.dirty.swap(false, std::sync::atomic::Ordering::AcqRel) {
            return Vec::new();
        }
        std::mem::take(&mut *self.invalidated.lock().unwrap_or_else(|p| p.into_inner()))
    }

    fn counted<T>(&self, r: Result<T, ForeignError>) -> Result<T, ForeignError> {
        self.fetches.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if r.is_err() {
            self.failures.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        r
    }

    /// The key document of `host` (see [`Client::key_document`]).
    pub fn keys_for(&self, host: &str, refresh: bool) -> Result<KeyDoc, ForeignError> {
        self.counted(self.client.key_document(host, refresh))
    }

    /// The mesh document of `host`, resolved with its key document (SPEC 9.6), cached.
    pub fn mesh(&self, host: &str) -> Result<MeshDoc, ForeignError> {
        self.counted(self.client.resolve(host))
    }

    /// Brings the bindings of a foreign `name` up to date (when not confirmed within the TTL).
    pub fn ensure_name(&self, name: &str) -> Result<(), ForeignError> {
        self.refuse_listed(host_of(name))?;
        if !self.is_foreign(name) {
            return Ok(());
        }
        if let Some(c) = self.names.lock().unwrap_or_else(|p| p.into_inner()).get(name) {
            if c.at.elapsed() < self.ttl_binding {
                return Ok(());
            }
        }
        let now = self.clock.now();
        let host = host_of(name);
        let local = self
            .store
            .resolve_binding(name, END)
            .map_err(|e| ForeignError::unavailable(format!("store: {e}")))?
            .map(|b| (b.fn_hash, b.tx));
        let mut chain = Vec::new();
        let mut at: Option<String> = None;
        while let Some(b) = self.counted(self.client.binding(host, name, at.as_deref()))? {
            let b = (b.fn_hash, b.since);
            if Some(&b) == local.as_ref() {
                break;
            }
            if chain.len() >= MAX_WALK {
                return Err(ForeignError::unavailable(format!("{name}: more than {MAX_WALK} bindings")));
            }
            at = Some(before(&b.1).ok_or_else(|| ForeignError::unavailable("a binding at the first instant"))?);
            let stop = at.as_deref() < Some("0001-01-01T00:00:00.000000Z");
            chain.push(b);
            if stop {
                break;
            }
        }
        if let (Some(oldest), Some(l)) = (chain.last(), &local) {
            if oldest.1 <= l.1 {
                return Err(ForeignError::unavailable(format!("{name}: the other mesh's bindings do not extend ours")));
            }
        }
        for (fn_hash, since) in chain.iter().rev() {
            self.import_descriptor(host, fn_hash)?;
            self.store.bind_name(name, fn_hash, since).map_err(|e| store_refusal(&format!("bind {name}"), e))?;
        }
        self.names
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(name.to_string(), Confirmed { at: Instant::now(), instant: now, came: None });
        Ok(())
    }

    fn import_descriptor(&self, host: &str, fn_hash: &str) -> Result<(), ForeignError> {
        if self.store.descriptor(fn_hash).is_some() {
            return Ok(());
        }
        let body = self.counted(self.client.descriptor(host, fn_hash))?;
        let h = self
            .store
            .put_descriptor(&body)
            .map_err(|e| ForeignError::new(ErrorCode::FnHashMismatch, e.to_string()))?;
        if h != fn_hash {
            return Err(ForeignError::new(ErrorCode::FnHashMismatch, format!("{host} gave the descriptor {h}")));
        }
        Ok(())
    }

    /// The other mesh's answer for `cell` as of `asof` (now when `None`), checked as an
    /// envelope against the request and the signer's key document.
    fn fetch_cell(&self, cell: &Cell, asof: Option<&str>) -> Result<Fetched, ForeignError> {
        let host = host_of(&cell.ns);
        let reference = CellRef {
            ns: cell.ns.clone(),
            fn_name: cell.fn_name.clone(),
            args: cell.args.clone(),
            asof: asof.map(str::to_string),
        };
        let uri = format_uri(&reference);
        let request = Request::new(&cell.id(), asof).map_err(|_| ForeignError::unavailable("request"))?;
        let f = match self.counted(self.client.cell(host, &uri["cell://".len()..], &request)) {
            Ok(f) => f,
            Err(e) if e.code == ErrorCode::Envelope => return Err(ForeignError::unavailable(e.detail)),
            Err(e) => return Err(e),
        };
        if let Some(said) = f.answer.stop {
            return Ok(Fetched::Stopped(said));
        }
        match (f.answer.outcome.as_str(), f.answer.receipt) {
            ("ok" | "stale", Some(r)) => {
                let bytes = datumesh_core::json::parse(&f.body)
                    .ok()
                    .and_then(|v| v.get("receipt").map(datumesh_core::json::Value::to_jcs))
                    .ok_or_else(|| ForeignError::unavailable("receipt"))?;
                Ok(Fetched::Receipt(bytes, Box::new(r)))
            }
            ("not_covered", _) => Ok(Fetched::NotCovered),
            (o, _) => Err(ForeignError::unavailable(format!("{host}: {o}"))),
        }
    }

    /// The versions of `cell` its mesh lists (9.8) after `after_tx`, with their receipts, when
    /// its mesh document has the versions endpoint; `Ok(None)` when it has none.
    fn listed_versions(&self, cell: &Cell, after_tx: Option<&str>) -> Result<Option<Vec<Version>>, ForeignError> {
        let host = host_of(&cell.ns);
        let mesh = self.mesh(host)?;
        if !mesh.endpoints.contains_key("versions") {
            return Ok(None);
        }
        let reference =
            CellRef { ns: cell.ns.clone(), fn_name: cell.fn_name.clone(), args: cell.args.clone(), asof: None };
        let uri = format_uri(&reference);
        let mut rest = uri["cell://".len()..].to_string();
        if let Some(t) = after_tx
            .and_then(datumesh_formula::calendar::parse_instant)
            .and_then(|us| datumesh_formula::calendar::instant_text(us + 1))
        {
            rest.push(if rest.contains('?') { '&' } else { '?' });
            rest.push_str(&format!("from={t}"));
        }
        let mut page = self.counted(self.client.versions(host, &rest))?;
        let mut out = Vec::new();
        loop {
            if page.cell.get("fn_hash").and_then(datumesh_core::json::Value::as_str) != Some(cell.fn_hash.as_str()) {
                return Err(ForeignError::unavailable(format!("{host}: the versions of another function")));
            }
            for v in &page.versions {
                let bytes = self.counted(self.client.receipt(host, &v.receipt))?;
                let r = Receipt::from_json(&bytes).map_err(|e| ForeignError::new(e.code(), e.to_string()))?;
                if r.cell().id() != cell.id() || r.tx() != v.tx {
                    return Err(ForeignError::unavailable(format!("{host}: a version of another cell")));
                }
                out.push((bytes, Box::new(r)));
                if out.len() > MAX_WALK {
                    return Err(ForeignError::unavailable(format!("{host}: more than {MAX_WALK} versions")));
                }
            }
            match page.next.clone() {
                Some(n) => page = self.counted(self.client.versions_at(&n))?,
                None => break,
            }
        }
        Ok(Some(out))
    }

    /// Brings the versions of a foreign stored cell up to date (when not confirmed within the
    /// TTL). `Ok(true)` when versions were added.
    pub fn ensure_cell(&self, cell: &Cell) -> Result<bool, ForeignError> {
        take_stopped();
        self.refuse_listed(host_of(&cell.function_name()))?;
        let id = cell.id();
        if matches!(self.confirmed(&id), Some((true, _))) {
            return Ok(false);
        }
        let now = self.clock.now();
        let name = cell.function_name();
        let current = self
            .store
            .resolve_binding(&name, &now)
            .map_err(|e| ForeignError::unavailable(format!("store: {e}")))?
            .map(|b| b.fn_hash);
        if current.as_deref() != Some(cell.fn_hash.as_str()) {
            if self.confirmed(&id).is_some() {
                // A cell of an earlier binding, imported while current, by this mesh before it was started too: its
                // versions are final.
                return Ok(false);
            }
            return Err(ForeignError::unavailable(format!(
                "{name}: a cell of an earlier binding is not resolved in 0.1.x"
            )));
        }
        let local = self.store.latest(&id).map_err(|e| ForeignError::unavailable(format!("store: {e}")))?;
        // Oldest first.
        let chain: Vec<(Vec<u8>, Box<Receipt>)> =
            match self.listed_versions(cell, local.as_ref().map(|v| v.tx.as_str()))? {
                Some(listed) => listed,
                None => {
                    let mut chain: Vec<(Vec<u8>, Box<Receipt>)> = Vec::new();
                    let mut at: Option<String> = None;
                    loop {
                        match self.fetch_cell(cell, at.as_deref())? {
                            Fetched::NotCovered => break,
                            // It has no value now, and says why. Before a version it gave, a stop ends the history.
                            Fetched::Stopped(said) if at.is_none() => {
                                let why = format!("{}: its mesh answers that it stopped: {}", name, said.text);
                                STOPPED.with(|s| *s.borrow_mut() = Some(said));
                                return Err(ForeignError::unavailable(why));
                            }
                            Fetched::Stopped(_) => break,
                            Fetched::Receipt(bytes, r) => {
                                if local.as_ref().is_some_and(|v| v.receipt_hash == r.hash()) {
                                    break;
                                }
                                if chain.iter().any(|(_, c)| c.hash() == r.hash()) || chain.len() >= MAX_WALK {
                                    return Err(ForeignError::unavailable(format!(
                                        "{name}: the other mesh's history does not end"
                                    )));
                                }
                                let start = std::cmp::max(r.tx(), r.asof()).to_string();
                                let next = before(&start);
                                chain.push((bytes, r));
                                match next {
                                    Some(t) => at = Some(t),
                                    None => break,
                                }
                            }
                        }
                    }
                    chain.reverse();
                    chain
                }
            };
        if let (Some((_, oldest)), Some(l)) = (chain.first(), &local) {
            if oldest.tx() <= l.tx.as_str() {
                return Err(ForeignError::unavailable(format!("{name}: the other mesh's versions do not extend ours")));
            }
        }
        // A value is of its function's type (8.1): the whole history is checked before any of it is written, so that a
        // refused version never leaves the one before it standing as the answer.
        if !chain.is_empty() {
            let bytes = self
                .store
                .descriptor(&cell.fn_hash)
                .ok_or_else(|| ForeignError::unavailable(format!("{name}: no descriptor {}", cell.fn_hash)))?;
            let fd = crate::unrunnable::descriptor(&bytes).map_err(|e| ForeignError::new(e.code(), e.to_string()))?;
            for (_, r) in &chain {
                datumesh_core::check_return_value(&fd, r.value()).map_err(|e| {
                    let at = crate::publish::cell_text(&name, &cell.args);
                    ForeignError::new(e.code(), format!("{at}: the version of {}: {}", r.tx(), e.detail()))
                })?;
            }
        }
        let added = !chain.is_empty();
        for (bytes, r) in &chain {
            self.ensure_namespace(r.signer_host())?;
            let h = self.store.put_receipt(bytes).map_err(|e| store_refusal("put_receipt", e))?;
            self.store.put_version(&id, r.tx(), &h).map_err(|e| store_refusal("put_version", e))?;
            self.imported.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        if added {
            self.invalidated.lock().unwrap_or_else(|p| p.into_inner()).push(id.clone());
            self.dirty.store(true, std::sync::atomic::Ordering::Release);
        }
        let came = added.then(|| self.clock.now());
        if let Some(came) = &came {
            note_came(&id, came, local.is_none());
        }
        let mut cells = self.cells.lock().unwrap_or_else(|p| p.into_inner());
        let came = came.or_else(|| cells.get(&id).and_then(|c| c.came.clone()));
        cells.insert(id, Confirmed { at: Instant::now(), instant: now, came });
        drop(cells);
        self.any.store(true, std::sync::atomic::Ordering::Release);
        Ok(added)
    }

    /// Puts the signer host's key document (as cached, fetched from that host) in the store,
    /// unless the store's is the same. Never for a host this mesh owns.
    fn ensure_namespace(&self, host: &str) -> Result<(), ForeignError> {
        self.refuse_listed(host)?;
        if self.owned.iter().any(|h| h == host) {
            return Ok(());
        }
        self.keys_for(host, false)?;
        self.store_key_document(host)
    }

    /// Before this mesh computes a function under a host it does not own (a formula of
    /// another mesh, evaluated here): the publisher's key document, as cached (fetched again
    /// after its TTL), put in the store, where the engine reads its declarations (SPEC 8.5,
    /// spec-0.4.3). No HTTP response from the host is `E_FOREIGN_UNAVAILABLE`, its detail
    /// first in the error's `detail` ([`ForeignError::foreign_detail`]). Nothing for a
    /// namespace this mesh owns, or with cross-mesh resolution off. Since 0.2.1.
    pub fn ensure_publisher(&self, ns: &str) -> Result<(), ForeignError> {
        self.refuse_listed(host_of(ns))?;
        if !self.is_foreign(ns) {
            return Ok(());
        }
        let host = host_of(ns);
        self.counted(self.client.publisher_key_document(host))?;
        self.store_key_document(host)
    }

    /// The cached key document of `host`, put in the store unless the store's is the same.
    fn store_key_document(&self, host: &str) -> Result<(), ForeignError> {
        let bytes = self
            .client
            .key_document_bytes(host)
            .ok_or_else(|| ForeignError::new(ErrorCode::KeyUnavailable, host.to_string()))?;
        let stored = self.store.namespace(host).map_err(|e| ForeignError::unavailable(format!("store: {e}")))?;
        if stored.as_ref().map(|n| n.keydoc.as_slice()) != Some(bytes.as_slice()) {
            self.store
                .put_namespace(host, &bytes, &self.clock.now())
                .map_err(|e| ForeignError::new(ErrorCode::KeyDoc, format!("put_namespace {host}: {e}")))?;
        }
        Ok(())
    }

    /// Gives the foreign runtime the mesh's engine, once it is built (see the `engine` field).
    pub(crate) fn set_engine(&self, engine: std::sync::Weak<datumesh_engine::Engine>) {
        let _ = self.engine.set(engine);
    }

    /// The foreign stored cells the answer of receipt `receipt_hash` rests on as of `asof` (`named`: a time the request
    /// names, not now), through what it reads now ([`Foreign::reads_now`]), bounded.
    ///
    /// Kept by receipt while they stand: the same receipt can come to rest on other cells, when the figure is kept
    /// because its value came out equal.
    fn foreign_deps(
        &self,
        receipt_hash: &str,
        asof: &str,
        named: bool,
        metrics: Option<&crate::metrics::Metrics>,
    ) -> Result<Arc<Vec<Cell>>, ForeignError> {
        let key = if named { format!("{receipt_hash} {asof}") } else { receipt_hash.to_string() };
        // Before anything is read: what is written meanwhile is then seen by the next request.
        let marker = self.store.change_marker().ok();
        let kept = self.deps.lock().unwrap_or_else(|p| p.into_inner()).get(&key).cloned();
        if let Some(d) = kept {
            if self.deps_stand(&d, receipt_hash, asof, marker.as_ref()) {
                return Ok(d.cells);
            }
        }
        // A writer still open may be counted in the marker and not be visible yet: such a marker is not kept.
        let marker = marker.filter(|_| matches!(self.store.writers_in_flight(), Ok(None)));
        let seq = self.store.seq_horizon().unwrap_or(0);
        let engine = self.engine.get().and_then(std::sync::Weak::upgrade);
        let deadline = Instant::now() + self.budget;
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut sure = true;
        // Each entry carries the asof of the receipt that cites it: a slice's members are rebuilt as of it (G6).
        let mut todo: Vec<(String, Option<String>)> = vec![(receipt_hash.to_string(), None)];
        while let Some((h, citing)) = todo.pop() {
            if !seen.insert(h.clone()) || seen.len() > 100_000 {
                continue;
            }
            if h.starts_with("slice:") {
                // A list of this mesh's recorded cells rests on nothing foreign.
                if self.stored_list(&h).is_some_and(|(s, _)| !self.is_foreign(&s.function_name())) {
                    continue;
                }
                if let Some(e) = &engine {
                    let m = crate::manifest_route::members_for_reader(
                        &*self.store,
                        e,
                        metrics,
                        &h,
                        citing.as_deref(),
                        deadline,
                    );
                    // Nor does one that has no row: such a list was read at the keys of other lists.
                    let own = |s: &Slice| self.is_recorded(s) && !self.is_foreign(&s.function_name());
                    if m.as_ref().is_some_and(|m| own(m.slice())) {
                        continue;
                    }
                    for x in m.iter().flat_map(|m| m.members()) {
                        // The member as it is now: its own receipt may be another of the same value.
                        let now = self.receipt_now(x, asof)?.map_or_else(|| x.clone(), |(h, _)| h);
                        todo.push((now, citing.clone()));
                    }
                }
                continue;
            }
            let Some(bytes) = self.store.receipt(&h) else {
                // Made by an evaluation that stores nothing: looked for again next time.
                sure = false;
                continue;
            };
            let Ok(r) = Receipt::from_json(&bytes) else { continue };
            if r.inputs().is_empty() {
                if self.is_foreign(&r.cell().ns) {
                    out.push(r.cell().clone());
                }
                continue;
            }
            let reads = self.reads_now(&r, asof, engine.as_deref(), metrics, deadline)?;
            sure &= reads.sure;
            let at = Some(r.asof().to_string());
            todo.extend(reads.entries.into_iter().map(|x| (x, at.clone())));
        }
        let cells = Arc::new(out);
        let mut deps = self.deps.lock().unwrap_or_else(|p| p.into_inner());
        if sure {
            if deps.len() > 100_000 {
                deps.clear();
            }
            deps.insert(key, Deps { cells: cells.clone(), marker, seq });
        } else {
            deps.remove(&key);
        }
        Ok(cells)
    }

    /// Whether the cells found for an answer are still those it rests on: nothing was written since they were looked
    /// for, or nothing its lineage names was (the engine's check, which names what the figure rests on now).
    fn deps_stand(&self, d: &Deps, receipt_hash: &str, asof: &str, marker: Option<&ChangeMarker>) -> bool {
        let (Some(then), Some(now)) = (&d.marker, marker) else { return false };
        if then == now {
            return true;
        }
        // The catalogue's counter moves with every name bound.
        if then.catalogue != now.catalogue || d.seq <= 0 {
            return false;
        }
        let Some(r) = self.store.receipt(receipt_hash).and_then(|b| Receipt::from_json(&b).ok()) else { return false };
        let Ok(Some((v, Some(row)))) = self.store.held_check(&r.cell().id(), asof) else { return false };
        // Current versions, whatever the asof: one more look is only slower.
        v.receipt_hash == receipt_hash && self.store.high_water(&row.lineage, None).is_ok_and(|hw| hw.fn_seq <= d.seq)
    }

    /// Whether `name` means the function `fn_hash` as of `asof`.
    fn means(&self, name: &str, fn_hash: &str, asof: &str) -> Result<bool, ForeignError> {
        let now = self.store.resolve_name(name, asof);
        Ok(now.map_err(|e| ForeignError::unavailable(format!("store: {e}")))?.as_deref() == Some(fn_hash))
    }

    /// The receipt that answers now, as of `asof`, for the cell of receipt `hash`, and whether its value is the one of
    /// `hash` and its name still means its function; `None` when the cell has no answer in the store.
    fn receipt_now(&self, hash: &str, asof: &str) -> Result<Option<(String, bool)>, ForeignError> {
        let failed = |e: datumesh_store::Error| ForeignError::unavailable(format!("store: {e}"));
        let read = |h: &str| self.store.receipt(h).and_then(|b| Receipt::from_json(&b).ok());
        let Some(cited) = read(hash) else { return Ok(None) };
        let id = cited.cell().id();
        let found = match self.store.stored_asof(&id, asof).map_err(failed)? {
            Some(v) => Some(v),
            None => self.store.computed_asof(&id, asof).map_err(failed)?,
        };
        let Some(v) = found.filter(|v| !v.withdrawn) else { return Ok(None) };
        // A name bound to another function since: the figure reads another cell under it (a pinned read is asked again,
        // which is only slower).
        if !self.means(&cited.cell().function_name(), &cited.cell().fn_hash, asof)? {
            return Ok(Some((v.receipt_hash, false)));
        }
        if v.receipt_hash == hash {
            return Ok(Some((v.receipt_hash, true)));
        }
        let same = read(&v.receipt_hash).is_some_and(|now| now.value() == cited.value());
        Ok(Some((v.receipt_hash, same)))
    }

    /// What the computed figure of receipt `r` reads as of `asof`.
    ///
    /// A receipt says what its value was first worked out from. A figure whose value came out equal after a change keeps
    /// it, though it may read other cells now (`if a then b else c`, `a` changed). While every input it cites has the
    /// value it had, the figure reads those inputs, each at its receipt of now. Else the engine evaluates it once more,
    /// unsigned: that says what it reads, and brings its foreign reads up to date on the way ([`CrossMesh`]).
    fn reads_now(
        &self,
        r: &Receipt,
        asof: &str,
        engine: Option<&Engine>,
        metrics: Option<&crate::metrics::Metrics>,
        deadline: Instant,
    ) -> Result<Reads, ForeignError> {
        let cited = |sure| Reads { entries: r.inputs().to_vec(), sure };
        let Some(engine) = engine else { return Ok(cited(false)) };
        let mut entries = Vec::with_capacity(r.inputs().len());
        let mut moved = false;
        for i in r.inputs() {
            if i.starts_with("slice:") {
                moved = !self.list_stands(i, r.asof(), asof, engine, metrics, deadline)?;
                entries.push(i.clone());
            } else {
                match self.receipt_now(i, asof)? {
                    Some((now, true)) => entries.push(now),
                    _ => moved = true,
                }
            }
            if moved {
                break;
            }
        }
        if !moved {
            return Ok(Reads { entries, sure: true });
        }
        FAILED.with(|f| *f.borrow_mut() = None);
        if let Some(entries) = engine.evaluation(r.cell(), asof).and_then(|e| e.lineage) {
            return Ok(Reads { entries, sure: true });
        }
        // The other mesh was not reached: the answer is not known to be current, as for a cell the receipt cites.
        match FAILED.with(|f| f.borrow_mut().take()) {
            Some(e) => Err(e),
            None => {
                tracing::debug!(target: "datumesh_http", cell_id = %r.cell().id(), asof, "what a kept figure reads now is not known: its receipt's inputs are refreshed");
                Ok(cited(false))
            }
        }
    }

    /// The list `entry` and its member-set row, when it is one of recorded cells and the row is held.
    fn stored_list(&self, entry: &str) -> Option<(Slice, MemberSet)> {
        let row = self.store.member_set(entry).ok().flatten()?;
        let slice = Slice::from_json(&row.slice).ok()?;
        self.is_recorded(&slice).then_some((slice, row))
    }

    /// Whether `slice` is of recorded cells, not of worked-out ones.
    fn is_recorded(&self, slice: &Slice) -> bool {
        let desc = self.store.descriptor(slice.fn_hash()).and_then(|b| crate::unrunnable::descriptor(&b).ok());
        desc.is_some_and(|d| d.lang == "stored")
    }

    /// Whether the list `entry`, cited by a receipt of `cited_at`, still has the members it had, with the same values.
    fn list_stands(
        &self,
        entry: &str,
        cited_at: &str,
        asof: &str,
        engine: &Engine,
        metrics: Option<&crate::metrics::Metrics>,
        deadline: Instant,
    ) -> Result<bool, ForeignError> {
        // Recorded cells: no version of the list since it was read.
        if let Some((slice, row)) = self.stored_list(entry) {
            let seq = self.store.slice_seq(&slice).map_err(|e| ForeignError::unavailable(format!("store: {e}")))?;
            return Ok(asof >= row.asof.as_str()
                && seq == row.seen_seq
                && self.means(&slice.function_name(), slice.fn_hash(), asof)?);
        }
        // Worked-out cells: which they are follows from the definition or from the figure's other inputs.
        let members =
            crate::manifest_route::members_for_reader(&*self.store, engine, metrics, entry, Some(cited_at), deadline);
        let Some(members) = members else { return Ok(false) };
        let slice = members.slice();
        // Recorded cells without a row: the list was read at the keys of other lists (`for_each` over `where`, 15.13), and the
        // entry does not say so. It is judged as the whole list, which stands when it has these members and no other: a new cell
        // at one of the keys is named by nothing.
        if !slice.is_version_slice() && self.is_recorded(slice) {
            let cited = members.members().len();
            let now = self.store.slice_member_hashes(slice, asof, cited + 1);
            if now.map_err(|e| ForeignError::unavailable(format!("store: {e}")))?.len() != cited
                || !self.means(&slice.function_name(), slice.fn_hash(), asof)?
            {
                return Ok(false);
            }
        }
        for m in members.members() {
            if !matches!(self.receipt_now(m, asof)?, Some((_, true))) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Confirms the foreign cells an answer rests on, for an answer as of `asof`: those not
    /// confirmed within the TTL and confirmed before `asof` are fetched again. `Ok(true)` when
    /// versions were added (the caller answers again).
    pub fn refresh_deps(&self, receipt_hash: &str, asof: &str) -> Result<bool, ForeignError> {
        self.refresh_deps_counted(receipt_hash, asof, false, None)
    }

    /// [`Foreign::refresh_deps`], counting the rebuilds it makes in `metrics` (the mesh's own calls); `named`: `asof` is
    /// one the request names.
    pub(crate) fn refresh_deps_counted(
        &self,
        receipt_hash: &str,
        asof: &str,
        named: bool,
        metrics: Option<&crate::metrics::Metrics>,
    ) -> Result<bool, ForeignError> {
        if !self.any_cells() {
            return Ok(false);
        }
        let cells = self.foreign_deps(receipt_hash, asof, named, metrics)?;
        // Looking for them may have imported versions already.
        let mut added = self.dirty.load(std::sync::atomic::Ordering::Acquire);
        for cell in cells.iter() {
            let stale = match self.confirmed(&cell.id()) {
                Some((fresh, instant)) => !fresh && asof > instant.as_str(),
                None => true,
            };
            if stale {
                added |= self.ensure_cell(cell)?;
            }
        }
        Ok(added)
    }

    /// For a request about a foreign name as of `asof` (now when `None`): its bindings and,
    /// for a stored function's cell, its versions, brought up to date when needed.
    pub fn prepare(&self, cell: &Cell, stored: bool, asof: Option<&str>) -> Result<(), ForeignError> {
        if !self.is_foreign(&cell.function_name()) || !stored {
            return Ok(());
        }
        let fresh = match self.confirmed(&cell.id()) {
            Some((fresh, instant)) => fresh || asof.is_some_and(|a| a <= instant.as_str()),
            None => false,
        };
        if !fresh {
            self.ensure_cell(cell)?;
        }
        Ok(())
    }
}

/// The checks of other meshes' cells (16.10), for the names that are resolved across meshes.
impl OtherMeshes for Foreign {
    fn says(&self, fn_name: &str, asof: Option<&str>) -> bool {
        let host = host_of(fn_name);
        // What is known here is the store's: this mesh's own names, those hosted here, and all when it asks no other mesh.
        if !self.enabled || self.owned.iter().any(|h| h == host) || self.is_hosted(host) {
            return false;
        }
        if self.is_foreign(fn_name) {
            return self.classes.has_check(&self.client, host, fn_name, asof) != Some(false);
        }
        // A mesh that may not be asked: not known, unless the name can be no method or its class stands here.
        // As of the instant asked about: a class held here only since then says nothing of it.
        let at = asof.unwrap_or(END);
        class_of(fn_name).is_some_and(|(class, _)| !matches!(self.store.resolve_class_binding(class, at), Ok(Some(_))))
    }

    fn theirs(&self, fn_name: &str) -> bool {
        // One that may not be asked, and of which something is known here, is looked at here.
        self.is_foreign(fn_name)
    }

    fn checks(&self, cell: &Cell, asof: Option<&str>) -> Result<Checks, Unsaid> {
        if !self.is_foreign(&cell.function_name()) {
            return Err(Unsaid::Mesh);
        }
        match self.counted(self.client.cell_with_checks(host_of(&cell.ns), cell, asof)) {
            Ok(answer) => answer.checks_said(),
            // No answer came back at all: not from this mesh, for any cell.
            Err(e) if e.foreign_detail().is_some() => Err(Unsaid::Mesh),
            Err(e) => {
                tracing::info!(target: "datumesh_http", cell_id = %cell.id(), code = e.code.as_str(), detail = %e.detail, "the checks of another mesh's cell");
                Err(Unsaid::Cell)
            }
        }
    }
}

/// A runtime with cross-mesh reads in front of it (see the module documentation).
pub struct CrossMesh {
    inner: Arc<dyn Runtime>,
    foreign: Arc<Foreign>,
}

impl CrossMesh {
    /// `inner`, reading foreign names through `foreign`.
    pub fn new(inner: Arc<dyn Runtime>, foreign: Arc<Foreign>) -> CrossMesh {
        CrossMesh { inner, foreign }
    }
}

impl Runtime for CrossMesh {
    fn lang(&self) -> &str {
        self.inner.lang()
    }

    fn evaluate(
        &self,
        descriptor: &FunctionDescriptor,
        cell: &Cell,
        inputs: &mut dyn Inputs,
        budget: &mut Budget,
    ) -> Result<Scalar, EvalError> {
        // Since 0.2.1: the publisher's declarations, for licence inheritance (SPEC 8.5).
        self.foreign.ensure_publisher(&cell.ns).map_err(noted)?;
        for name in &descriptor.inputs {
            self.foreign.ensure_name(name).map_err(noted)?;
        }
        let mut w = Through { inner: inputs, foreign: &self.foreign, said: None };
        let out = self.inner.evaluate(descriptor, cell, &mut w, budget);
        match w.said.take() {
            // Whatever the runtime made of it, but a time after the asof comes before the cells (15.13).
            Some(said) if !matches!(out, Err(EvalError::Fault(Fault::Future))) => {
                // Another mesh's word for this instant: an answer that depends on the asof is not kept for a later one, so
                // that mesh is asked again.
                inputs.asof();
                Err(EvalError::StoppedElsewhere(said))
            }
            _ => out,
        }
    }

    fn asof_dependent(&self, descriptor: &FunctionDescriptor) -> bool {
        self.inner.asof_dependent(descriptor)
    }

    fn stopping(&self, descriptor: &FunctionDescriptor) -> Stopping {
        self.inner.stopping(descriptor)
    }

    fn catches(&self, descriptor: &FunctionDescriptor) -> bool {
        self.inner.catches(descriptor)
    }
}

/// The inputs of one evaluation, foreign reads imported first.
struct Through<'a> {
    inner: &'a mut dyn Inputs,
    foreign: &'a Foreign,
    /// What another mesh said of a cell read that stopped there.
    said: Option<Stopped>,
}

impl Through<'_> {
    fn pre(&mut self, name: &str, args: &Args, at: Option<&str>) -> Result<(), EvalError> {
        if !self.foreign.is_foreign(name) {
            return Ok(());
        }
        self.foreign.ensure_name(name).map_err(noted)?;
        let Some(b) = self.inner.binding_peek(name, at)? else {
            return Ok(());
        };
        if b.descriptor.lang != "stored" {
            return Ok(());
        }
        let (ns, f) = name.rsplit_once('/').unwrap_or((name, ""));
        let cell = Cell { ns: ns.to_string(), fn_name: f.to_string(), fn_hash: b.fn_hash.clone(), args: args.clone() };
        if let Err(e) = self.foreign.ensure_cell(&cell) {
            return Err(match take_stopped() {
                Some(said) => {
                    self.said = Some(said);
                    EvalError::Fault(Fault::Stop)
                }
                None => noted(e),
            });
        }
        Ok(())
    }
}

impl Through<'_> {
    /// Before a list of `fn_name` is read, whole, by value or at keys: the name brought up to date. A list of another mesh's
    /// recorded function is refused, whatever part of it is asked: which cells it has is known to that mesh alone.
    fn pre_list(&mut self, fn_name: &str) -> Result<(), EvalError> {
        if !self.foreign.is_foreign(fn_name) {
            return Ok(());
        }
        self.foreign.ensure_name(fn_name).map_err(noted)?;
        match self.inner.binding_peek(fn_name, None)? {
            Some(b) if b.descriptor.lang == "stored" => Err(list_refused(fn_name).eval()),
            _ => Ok(()),
        }
    }
}

impl Inputs for Through<'_> {
    fn read(&mut self, fn_name: &str, args: &Args) -> Result<Scalar, EvalError> {
        self.pre(fn_name, args, None)?;
        self.inner.read(fn_name, args)
    }

    fn read_cell(&mut self, fn_name: &str, args: &Args) -> Result<Input, EvalError> {
        self.pre(fn_name, args, None)?;
        self.inner.read_cell(fn_name, args)
    }

    fn read_asof(&mut self, fn_name: &str, args: &Args, t: &str) -> Result<Input, EvalError> {
        self.pre(fn_name, args, Some(t))?;
        self.inner.read_asof(fn_name, args, t)
    }

    fn read_slice(&mut self, fn_name: &str, pattern: &SlicePattern) -> Result<Vec<Member>, EvalError> {
        self.pre_list(fn_name)?;
        self.inner.read_slice(fn_name, pattern)
    }

    fn read_where(&mut self, fn_name: &str, pattern: &SlicePattern, value: &Scalar) -> Result<Vec<Member>, EvalError> {
        self.pre_list(fn_name)?;
        self.inner.read_where(fn_name, pattern, value)
    }

    fn read_slice_at_keys(
        &mut self,
        fn_name: &str,
        pattern: &SlicePattern,
        keys: &KeySet,
    ) -> Result<Vec<Member>, EvalError> {
        self.pre_list(fn_name)?;
        self.inner.read_slice_at_keys(fn_name, pattern, keys)
    }

    fn read_slice_at(
        &mut self,
        fn_name: &str,
        pattern: &SlicePattern,
        cells: &[Args],
    ) -> Result<Vec<Member>, EvalError> {
        if self.foreign.is_foreign(fn_name) {
            self.foreign.ensure_name(fn_name).map_err(noted)?;
        }
        self.inner.read_slice_at(fn_name, pattern, cells)
    }

    fn read_versions(&mut self, fn_name: &str, args: &Args, from: &str, to: &str) -> Result<Vec<Input>, EvalError> {
        self.pre(fn_name, args, None)?;
        self.inner.read_versions(fn_name, args, from, to)
    }

    fn read_pinned(&mut self, fn_name: &str, fn_hash: &str, args: &Args) -> Result<Input, EvalError> {
        // A pinned read (`super`, 16.3) resolves no name: nothing to fetch by name first. The cell it
        // reads is the engine's own (a foreign mesh's cell is read through its own namespace).
        self.inner.read_pinned(fn_name, fn_hash, args)
    }

    fn binding(&mut self, fn_name: &str, at: Option<&str>) -> Result<Option<FnBinding>, EvalError> {
        self.foreign.ensure_name(fn_name).map_err(noted)?;
        self.inner.binding(fn_name, at)
    }

    fn asof(&mut self) -> String {
        self.inner.asof()
    }

    fn binding_peek(&mut self, fn_name: &str, at: Option<&str>) -> Result<Option<FnBinding>, EvalError> {
        self.foreign.ensure_name(fn_name).map_err(noted)?;
        self.inner.binding_peek(fn_name, at)
    }

    fn asof_compare(&mut self, t: &str) -> Result<std::cmp::Ordering, EvalError> {
        self.inner.asof_compare(t)
    }

    fn read_blob(&mut self, sha256: &str, length: u64) -> Result<Vec<u8>, EvalError> {
        self.inner.read_blob(sha256, length)
    }
}
