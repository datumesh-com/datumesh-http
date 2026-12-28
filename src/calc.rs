//! `POST /x/calc` (Build 2 Part 3 addition; CONTRACT-build2-part3-calc C1 and C3; D27, D30): a
//! formula over cells, evaluated in a scope and answered with its value, its type, the formula and
//! its canonical form, the asof, and the lineage of the cells it read.
//!
//! Nothing is written: no receipt, no version, no binding, no memo entry. The evaluator is the
//! formula crate's ([`eval::evaluate`]) over a [`Run`] that reads the store as a test run does
//! ([`testrun`]), and records each cell it reads. A computed cell is evaluated in the scope, never
//! stored; a stored one is read as its version answers at the asof. The answer is
//! `kind: "calculation"`: it has no receipt and no trust. The receipts of its lineage are the
//! signed ones the mesh serves at `/receipt/<hash>`.
//!
//! The released engine evaluates a bound function only (`Engine::whatif` names a cell of a
//! function in the store), so a formula that is not bound has no engine entry point in 0.5.0; this
//! module is the scope the engine's whatif runs in, over the same store reads.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use datumesh_core::json::{self, Value};
use datumesh_core::{Answer, Cell, ErrorCode, Fault, Receipt, Scalar, Slice, Stopped, Type};
use datumesh_engine::Figure;
use datumesh_formula::definition::{add_object_lists, Callees};
use datumesh_formula::eval::{self, Args, Binding, CellKey, PatternArg, SliceKey, Stop, Version, World};
use datumesh_formula::{check_descriptor, define, read_names, Code, Compiled, Env, Function, Signature};
use datumesh_store::{KeySet, SliceValue, Store};

use crate::apikeys::Principal;
use crate::call::canonical_call;
use crate::config::Rule;
use crate::envelope::{self, Cache, Reply};
use crate::foreign::ForeignError;
use crate::mesh::Inner;
use crate::publish::Callers;
use crate::testrun::{self, Built, Overlay};

/// The most bytes of a formula body (D30: more is `413` `E_TOO_LARGE`).
pub(crate) const MAX_FORMULA: usize = 4096;
/// The fuel of an evaluation: the engine's default (SPEC 15.12).
const FUEL: u64 = 10_000_000;

/// The members of a stored slice are read in keyset pages of this many (CONTRACT-patch-0.6.1 item 7, 7a (i)).
const PAGE: usize = 1_000;

/// The most trust labels the mesh keeps, by receipt hash (CONTRACT-patch-0.6.1 item 7, 7a (ii)); when full it is cleared.
pub(crate) const TRUST_LABELS_MAX: usize = 100_000;
/// How deep computed cells may nest (as a test run's).
const DEPTH: usize = 200;

/// What stops a calculation other than a formula code.
pub(crate) enum CalcError {
    /// The mesh's budget (`DATUMESH_BUDGET_MS`) ran out while members were read: `E_EVAL_BUDGET`.
    Budget,
    /// A cycle of computed cells: the calls of the path, its first and last the same.
    Cycle(Vec<String>),
    /// Computed cells nest deeper than the evaluator allows.
    Depth,
    /// Something this calculation does not read (a range of a stored slice, the versions of a
    /// computed function).
    Unsupported(String),
    /// The store failed, or a stored receipt is missing.
    Store(String),
    /// Another mesh's cell that is not held here could not be had from its mesh.
    Foreign(ForeignError),
    /// A licence or payment rule refuses a function the calculation reads: the answer to give.
    Refused(Reply),
}

/// One cell a calculation read, as the answer's lineage lists it.
pub(crate) struct Entry {
    call: String,
    /// The arguments of the call, as their lexical forms (a slice's members name their keys here).
    args: Args,
    receipt: Option<String>,
    publisher: String,
    trust: String,
}

/// The world of one calculation: the store as of its asof, the scope it is evaluated in, and what
/// it has read.
pub(crate) struct Run<'a> {
    inner: &'a Inner,
    store: &'a (dyn Store + Send + Sync),
    /// Planned writes: none, a calculation writes nothing.
    overlay: Overlay,
    principal: Option<&'a Principal>,
    asof: String,
    /// The calculation names no asof: other meshes' cells are looked at again when their time has passed.
    current: bool,
    deadline: Instant,
    used: u64,
    depth: usize,
    /// The computed cells being evaluated: their cell ids and calls, outermost first.
    stack: Vec<(String, String)>,
    built: BTreeMap<String, Arc<Built>>,
    lineage: Vec<Entry>,
    /// The lineage's keys: a call and its receipt, so that each is listed once.
    seen: HashSet<(String, Option<String>)>,
    /// The members of each stored slice this run has read, by slice key and hash (7a (iii)); fuel is still charged on
    /// every read.
    members: HashMap<String, Vec<(Args, Version)>>,
    /// The text of the evaluated body's own `stop`, until its evaluation ends.
    said: Option<String>,
    /// The stop of a cell read, with its call (15.12).
    stop: Option<Stopped>,
    /// Whether the functions of the slices asked about can stop.
    stops: HashMap<String, bool>,
    /// The cells the formula itself reads, when its checks are asked for (16.10).
    reads: Option<Reads>,
}

/// The cells a formula reads, not those that their own formulas read: each once, with its instant when that is earlier than
/// the calculation's.
#[derive(Default)]
struct Reads {
    cells: Vec<(Cell, Option<String>)>,
    /// The cells there, by id and instant, and the lists, by key.
    seen: HashSet<(String, Option<String>)>,
}

/// The call of a cell: `<name>(<arg>: <literal>, ...)`, as a formula writes it.
fn call_of(name: &str, args: &Args) -> String {
    let parts: Vec<String> = args.iter().map(|(k, v)| format!("{k}: {}", literal(v))).collect();
    format!("{name}({})", parts.join(", "))
}

/// A scalar as a formula literal: a string quoted, the rest as their lexical form.
fn literal(v: &Scalar) -> String {
    match v.ty() {
        Type::String => format!("\"{}\"", v.lexical().replace('\\', "\\\\").replace('"', "\\\"")),
        _ => v.lexical().to_string(),
    }
}

/// The publisher of a function name: its host (the first segment).
fn publisher_of(name: &str) -> &str {
    name.split('/').next().unwrap_or("")
}

/// The store's errors as a world error.
fn store_err(e: impl std::fmt::Display) -> CalcError {
    CalcError::Store(e.to_string())
}

impl<'a> Run<'a> {
    fn new(
        inner: &'a Inner,
        store: &'a (dyn Store + Send + Sync),
        asof: &str,
        current: bool,
        principal: Option<&'a Principal>,
    ) -> Run<'a> {
        Run {
            inner,
            store,
            overlay: Overlay::default(),
            principal,
            asof: asof.to_string(),
            current,
            deadline: Instant::now() + inner.config.budget,
            used: 0,
            depth: 0,
            stack: Vec::new(),
            built: BTreeMap::new(),
            lineage: Vec::new(),
            seen: HashSet::new(),
            members: HashMap::new(),
            said: None,
            stop: None,
            stops: HashMap::new(),
            reads: None,
        }
    }

    /// Notes that the formula itself reads the cell of the function `hash` named `name` at `args`, as of `at`: whether or
    /// not it has a value.
    fn reads_cell(&mut self, name: &str, hash: &str, args: &Args, at: &str) {
        let own = self.depth == 0;
        let Some(reads) = self.reads.as_mut().filter(|_| own) else { return };
        let (ns, fn_name) = name.rsplit_once('/').unwrap_or(("", name));
        let cell = Cell {
            ns: ns.to_string(),
            fn_name: fn_name.to_string(),
            fn_hash: hash.to_string(),
            args: testrun::core_args(args),
        };
        let at = (at < self.asof.as_str()).then(|| at.to_string());
        if reads.seen.insert((cell.id(), at.clone())) {
            reads.cells.push((cell, at));
        }
    }

    /// Notes that the formula itself reads the list `key` of recorded cells: the function `hash` named `name` at each of
    /// `members`.
    fn reads_list<'m>(&mut self, key: String, name: &str, hash: &str, members: impl Iterator<Item = &'m Args>) {
        let own = self.depth == 0;
        if !self.reads.as_mut().filter(|_| own).is_some_and(|r| r.seen.insert((key, None))) {
            return;
        }
        let at = self.asof.clone();
        for args in members {
            self.reads_cell(name, hash, args, &at);
        }
    }

    /// Records a read cell, once per call and receipt.
    fn note(&mut self, name: &str, args: &Args, receipt: Option<&str>, trust: &str) {
        let call = call_of(name, args);
        if !self.seen.insert((call.clone(), receipt.map(str::to_string))) {
            return;
        }
        self.lineage.push(Entry {
            call,
            args: args.clone(),
            receipt: receipt.map(str::to_string),
            publisher: publisher_of(name).to_string(),
            trust: trust.to_string(),
        });
    }

    /// The receipt with `hash`, parsed.
    fn receipt(&self, hash: &str) -> Result<Receipt, CalcError> {
        let bytes =
            self.store.receipt(hash).ok_or_else(|| CalcError::Store(format!("receipt {hash} is not stored")))?;
        Receipt::from_json(&bytes).map_err(store_err)
    }

    /// The trust a receipt this mesh serves has (5.5), as the envelope labels it.
    fn trust_of(&self, r: &Receipt) -> String {
        envelope::trust_label_of(r, &self.inner.config.host).as_str().to_string()
    }

    /// The licence or payment refusal of a function the calculation reads, when a rule has one
    /// and the principal does not hold it (the policy `whatif` applies to its target). `cell_id`
    /// is the cell a payment is for (a slice's function name, for a slice).
    fn refusal(&self, name: &str, cell_id: &str) -> Option<CalcError> {
        match self.inner.config.policy.rule(name)? {
            Rule::Principals(ps) => {
                if self.principal.is_some_and(|p| ps.contains(&p.id)) {
                    None
                } else {
                    Some(CalcError::Refused(envelope::answer_reply(&Answer::unlicensed(), Cache::NoStore)))
                }
            }
            Rule::Price { amount, currency } => {
                let authorise = format!("{}/pay/{}", self.inner.config.origin(), cell_id);
                let quote = datumesh_core::Quote { amount: amount.clone(), currency: currency.clone(), authorise };
                let a = Answer::payment_required(quote);
                Some(CalcError::Refused(envelope::answer_reply(&a, Cache::NoStore)))
            }
        }
    }

    /// Fails with the budget once its deadline has passed.
    fn tick(&self) -> Result<(), Code> {
        if Instant::now() > self.deadline {
            Err(Code::Budget)
        } else {
            Ok(())
        }
    }

    /// The compiled function `hash` named `name`: its signature and body, and its compiled form
    /// when it is computed (as a test run compiles it, with its callees bound at the asof).
    fn compile(&mut self, name: &str, hash: &str) -> Result<Arc<Built>, CalcError> {
        if let Some(b) = self.built.get(hash) {
            return Ok(b.clone());
        }
        let bytes = testrun::descriptor_of(self.store, &self.overlay, hash)
            .map_err(CalcError::Store)?
            .ok_or_else(|| CalcError::Store(format!("descriptor {hash} is not stored")))?;
        let v = json::parse(&bytes).map_err(store_err)?;
        let function = Function::from_value(&v).map_err(|e| CalcError::Store(e.0))?;
        let compiled = if function.lang == "formula" {
            let mut env = Env::new(name, function.signature.clone());
            for callee in &function.inputs {
                if callee == name {
                    continue;
                }
                if self.current {
                    self.inner.foreign.renew_name(callee);
                }
                if let Some((h, _)) =
                    testrun::binding_of(self.store, &self.overlay, callee, &self.asof).map_err(CalcError::Store)?
                {
                    let cb = testrun::descriptor_of(self.store, &self.overlay, &h)
                        .map_err(CalcError::Store)?
                        .ok_or_else(|| CalcError::Store(format!("descriptor {h} is not stored")))?;
                    let cv = json::parse(&cb).map_err(store_err)?;
                    env.add_function(callee, &cv).map_err(|e| CalcError::Store(e.0))?;
                }
            }
            for h in testrun::pins(&function.body) {
                if let Some(pb) = testrun::descriptor_of(self.store, &self.overlay, &h).map_err(CalcError::Store)? {
                    env.add_pinned(&json::parse(&pb).map_err(store_err)?).map_err(|e| CalcError::Store(e.0))?;
                }
            }
            Some(check_descriptor(name, &v, &env).map_err(store_err)?)
        } else {
            None
        };
        let b = Arc::new(Built { function: Arc::new(function), compiled });
        self.built.insert(hash.to_string(), b.clone());
        Ok(b)
    }

    /// Refuses a list of another mesh's recorded function, as the engine does: those held here are not all of them.
    fn own_list(&self, name: &str) -> Result<(), Stop<CalcError>> {
        if self.inner.foreign.is_foreign(name) {
            return Err(Stop::World(CalcError::Foreign(crate::foreign::list_refused(name))));
        }
        Ok(())
    }

    /// The members of a stored function's slice as of the asof, each with its receipt.
    fn stored_members(
        &mut self,
        slice: &SliceKey,
        hash: &str,
        ty_of: &Function,
    ) -> Result<Vec<(Args, Version)>, CalcError> {
        let mut obj = BTreeMap::new();
        for (k, p) in &slice.args {
            let v = match p {
                PatternArg::Value(s) => {
                    let ty = ty_of.signature.args.get(k).map(|d| d.ty).unwrap_or(s.ty());
                    Value::Object(vec![
                        ("type".into(), Value::String(ty.as_str().into())),
                        ("value".into(), Value::String(s.lexical().into())),
                    ])
                }
                PatternArg::Open => Value::String("*".into()),
                PatternArg::Range(..) => {
                    return Err(CalcError::Unsupported("a range over a stored slice is not read by calc".into()))
                }
            };
            obj.insert(k.clone(), v);
        }
        let (ns, f) = slice.name.rsplit_once('/').unwrap_or(("", slice.name.as_str()));
        let sv = Value::Object(vec![
            ("ns".into(), Value::String(ns.into())),
            ("fn".into(), Value::String(f.into())),
            ("fn_hash".into(), Value::String(hash.into())),
            ("args".into(), Value::Object(obj.into_iter().collect())),
        ]);
        let core = Slice::from_value(&sv).map_err(store_err)?;
        let t = self.asof.clone();
        // Keyset pages of PAGE members (7a (i)): each page's budget is checked, and its receipts are read with one call.
        let remaining = FUEL.saturating_sub(self.used) as usize;
        let mut pages: Vec<SliceValue> = Vec::new();
        let mut after: Option<Vec<u8>> = None;
        loop {
            self.tick().map_err(|_| CalcError::Budget)?;
            let page = self.store.slice_page(&core, &t, after.as_deref(), PAGE).map_err(store_err)?;
            let n = page.len();
            // At most the fuel left plus one is read: more members than that is the budget (CONTRACT-round-0.7-P HP8).
            if pages.len() + n > remaining {
                return Err(CalcError::Budget);
            }
            after = page.last().map(|v| v.sort_key.clone());
            pages.extend(page);
            if n < PAGE {
                break;
            }
        }
        self.listed(&slice.name, &pages)
    }

    /// The members `found` of a stored function's slice, each noted as read, with its receipt.
    fn listed(&mut self, name: &str, found: &[SliceValue]) -> Result<Vec<(Args, Version)>, CalcError> {
        let mut out = Vec::with_capacity(found.len());
        for chunk in found.chunks(PAGE) {
            let labels = self.trust_labels(chunk.iter().map(|sv| sv.version.receipt_hash.as_str()).collect())?;
            for sv in chunk {
                self.tick().map_err(|_| CalcError::Budget)?;
                let args = testrun::plain_args(&sv.cell.args);
                let receipt = sv.version.receipt_hash.clone();
                let trust = labels.get(&receipt).cloned().unwrap_or_default();
                self.note(name, &args, Some(&receipt), &trust);
                let version = Version {
                    value: sv.value.clone(),
                    receipt_hash: receipt,
                    tx: sv.version.tx.clone(),
                    asof: sv.version.asof.clone(),
                };
                out.push((args, version));
            }
        }
        Ok(out)
    }

    /// The trust label of each of `hashes` (receipts): the mesh's cache by hash, and the receipts it lacks read in one
    /// `receipts_many` call. A receipt that is not stored is `CalcError::Store`.
    fn trust_labels(&self, hashes: Vec<&str>) -> Result<HashMap<String, String>, CalcError> {
        let mut labels: HashMap<String, String> = HashMap::new();
        let mut missing: Vec<&str> = Vec::new();
        let mut asked: HashSet<&str> = HashSet::new();
        {
            let cache = self.inner.trust_labels.lock().unwrap_or_else(|p| p.into_inner());
            for h in hashes {
                if !asked.insert(h) {
                    continue;
                }
                match cache.get(h) {
                    Some(t) => {
                        labels.insert(h.to_string(), t.clone());
                    }
                    None => missing.push(h),
                }
            }
        }
        if missing.is_empty() {
            return Ok(labels);
        }
        let bytes = self.store.receipts_many(&missing).map_err(store_err)?;
        let mut fresh = Vec::with_capacity(missing.len());
        for (h, b) in missing.iter().zip(bytes) {
            let b = b.ok_or_else(|| CalcError::Store(format!("receipt {h} is not stored")))?;
            let r = Receipt::from_json(&b).map_err(store_err)?;
            fresh.push((h.to_string(), self.trust_of(&r)));
        }
        let mut cache = self.inner.trust_labels.lock().unwrap_or_else(|p| p.into_inner());
        for (h, t) in fresh {
            if cache.len() >= TRUST_LABELS_MAX {
                cache.clear();
            }
            cache.insert(h.clone(), t.clone());
            labels.insert(h, t);
        }
        Ok(labels)
    }
}

impl Run<'_> {
    /// The cell `cell` of the function `hash`, as of `t`: what a read by name resolves to, or a pinned one's.
    fn read_as(&mut self, cell: &CellKey, hash: &str, t: String) -> Result<Option<Version>, Stop<CalcError>> {
        let id = testrun::cell_id(&cell.name, hash, &cell.args);
        if let Some(e) = self.refusal(&cell.name, &id) {
            return Err(Stop::World(e));
        }
        self.reads_cell(&cell.name, hash, &cell.args, &t);
        let b = self.compile(&cell.name, hash).map_err(Stop::World)?;
        let call = call_of(&cell.name, &cell.args);
        let Some(c) = &b.compiled else {
            // A stored cell: its version as of the read's time, with the receipt that answers.
            let mut held = self.store.version_asof(&id, &t).map_err(|e| Stop::World(store_err(e)))?;
            let now = self.current && t == self.asof;
            if (held.is_none() || now) && self.inner.foreign.is_foreign(&cell.name) {
                // Not held here is not absent there, and what is held may be past its time: its mesh is asked, as for a cell.
                self.ask_its_mesh(cell, hash, &t)?;
                held = self.store.version_asof(&id, &t).map_err(|e| Stop::World(store_err(e)))?;
            }
            let Some(v) = held else {
                return Err(Stop::Code(Code::Absent));
            };
            let r = self.receipt(&v.receipt_hash).map_err(Stop::World)?;
            let trust = self.trust_of(&r);
            self.note(&cell.name, &cell.args, Some(&v.receipt_hash), &trust);
            return Ok(Some(Version {
                value: r.value().clone(),
                receipt_hash: v.receipt_hash,
                tx: v.tx,
                asof: v.asof,
            }));
        };
        // A computed cell: evaluated in the scope, never stored. Its lineage receipt is the stored
        // one that answers at the time, when that one says the same value.
        if let Some(i) = self.stack.iter().position(|(s, _)| *s == id) {
            let mut path: Vec<String> = self.stack[i..].iter().map(|(_, c)| c.clone()).collect();
            path.push(call);
            return Err(Stop::World(CalcError::Cycle(path)));
        }
        if self.depth >= DEPTH {
            return Err(Stop::World(CalcError::Depth));
        }
        self.stack.push((id.clone(), call));
        self.depth += 1;
        let r = eval::evaluate(c, &b.function, &cell.args, &t, self);
        self.depth -= 1;
        self.stack.pop();
        if let (Some(text), Err(Stop::Code(Code::Stop))) = (self.said.take(), &r) {
            let call = canonical_call(&cell.name, &testrun::core_args(&cell.args));
            self.stop = Stopped::new(&text).and_then(|s| s.with_cell(&call)).ok();
        }
        let out = r?;
        let mut stored = None;
        if let Some(v) = self.store.computed_asof(&id, &t).map_err(|e| Stop::World(store_err(e)))? {
            let r = self.receipt(&v.receipt_hash).map_err(Stop::World)?;
            if r.value() == &out.value {
                stored = Some((v.receipt_hash, self.trust_of(&r)));
            }
        }
        let (receipt, trust) = match stored {
            Some((h, t)) => (Some(h), t),
            None => (None, "computed".to_string()),
        };
        self.note(&cell.name, &cell.args, receipt.as_deref(), &trust);
        Ok(Some(Version { value: out.value, receipt_hash: receipt.unwrap_or_default(), tx: t.clone(), asof: t }))
    }

    /// Brings the versions of another mesh's recorded cell here as of `t`, when they are not confirmed. A mesh that cannot be
    /// reached is a failure, not an absence that `otherwise` fills; a stop there is one here (9.6, 15.12).
    fn ask_its_mesh(&mut self, cell: &CellKey, hash: &str, t: &str) -> Result<(), Stop<CalcError>> {
        let (ns, fn_name) = cell.name.rsplit_once('/').unwrap_or(("", &cell.name));
        let there = Cell {
            ns: ns.to_string(),
            fn_name: fn_name.to_string(),
            fn_hash: hash.to_string(),
            args: testrun::core_args(&cell.args),
        };
        let asked = self.inner.foreign.prepare(&there, true, Some(t));
        for id in self.inner.foreign.take_invalidated() {
            self.inner.version_added(&id);
        }
        let Err(e) = asked else { return Ok(()) };
        match crate::foreign::take_stopped() {
            Some(said) => {
                self.stop = Some(said);
                Err(Stop::Code(Code::Stop))
            }
            None => Err(Stop::World(CalcError::Foreign(e))),
        }
    }

    /// The cells `cells` of a computed function's slice, each evaluated, each with a value. One without a value makes the read
    /// `E_FORMULA_ABSENT`, whatever its own fault was, and one that stopped is its stop; where the function can stop, no other
    /// without a value ends the read until all are seen (15.12, 15.13).
    fn each(&mut self, slice: &SliceKey, cells: &[Args]) -> Result<Vec<(Args, Version)>, Stop<CalcError>> {
        let mut out = Vec::with_capacity(cells.len());
        let mut absent = false;
        for args in cells {
            let key = CellKey { name: slice.name.clone(), args: args.clone() };
            match self.read(&key, None) {
                Ok(Some(v)) => {
                    out.push((args.clone(), v));
                    continue;
                }
                Ok(None) => {}
                Err(Stop::Code(c)) if testrun::no_value(c) => {}
                Err(e) => return Err(e),
            }
            if !absent && !self.can_stop(&slice.name).map_err(Stop::World)? {
                return Err(Stop::Code(Code::Absent));
            }
            absent = true;
        }
        if absent {
            return Err(Stop::Code(Code::Absent));
        }
        Ok(out)
    }

    /// A stored function's slice of cells as the store takes it, for a read of its rows by value or at keys (15.13); `None`
    /// when its name is not bound. The rule of the function is asked as for the whole slice.
    fn cells_of(&mut self, slice: &SliceKey) -> Result<Option<Slice>, Stop<CalcError>> {
        let bound = testrun::binding_of(self.store, &self.overlay, &slice.name, &self.asof);
        let Some((hash, _)) = bound.map_err(|e| Stop::World(CalcError::Store(e)))? else { return Ok(None) };
        if let Some(e) = self.refusal(&slice.name, &slice.name) {
            return Err(Stop::World(e));
        }
        self.own_list(&slice.name)?;
        let b = self.compile(&slice.name, &hash).map_err(Stop::World)?;
        let cells = Slice::from_value(&eval::slice_object(&b.function, slice));
        cells.map(Some).map_err(|e| Stop::World(store_err(e)))
    }

    /// Whether the function `name` can stop, asked once.
    fn can_stop(&mut self, name: &str) -> Result<bool, CalcError> {
        if let Some(known) = self.stops.get(name) {
            return Ok(*known);
        }
        let can = testrun::can_stop(self.store, &self.overlay, name, &self.asof).map_err(CalcError::Store)?;
        self.stops.insert(name.to_string(), can);
        Ok(can)
    }
}

impl World for Run<'_> {
    type Error = CalcError;

    fn function(&mut self, name: &str, at: Option<&str>) -> Result<Option<Binding>, CalcError> {
        let at = at.map_or_else(|| self.asof.clone(), str::to_string);
        let Some((hash, start)) =
            testrun::binding_of(self.store, &self.overlay, name, &at).map_err(CalcError::Store)?
        else {
            return Ok(None);
        };
        let b = self.compile(name, &hash)?;
        Ok(Some(Binding { function: b.function.clone(), start }))
    }

    fn read(&mut self, cell: &CellKey, at: Option<&str>) -> Result<Option<Version>, Stop<CalcError>> {
        self.charge(1)?;
        let t = at.map_or_else(|| self.asof.clone(), str::to_string);
        let Some((hash, _)) = testrun::binding_of(self.store, &self.overlay, &cell.name, &t)
            .map_err(|e| Stop::World(CalcError::Store(e)))?
        else {
            return Err(Stop::Code(Code::Absent));
        };
        self.read_as(cell, &hash, t)
    }

    fn function_by_hash(&mut self, fn_hash: &str) -> Result<Option<Arc<Function>>, CalcError> {
        // Only a stored body pins a read (`super`, 16.3), and `compile` holds what it pins under no name.
        if let Some(b) = self.built.get(fn_hash) {
            return Ok(Some(b.function.clone()));
        }
        let Some(bytes) = testrun::descriptor_of(self.store, &self.overlay, fn_hash).map_err(CalcError::Store)? else {
            return Ok(None);
        };
        let v = json::parse(&bytes).map_err(store_err)?;
        Ok(Some(Arc::new(Function::from_value(&v).map_err(|e| CalcError::Store(e.0))?)))
    }

    fn read_pinned(&mut self, fn_hash: &str, cell: &CellKey) -> Result<Option<Version>, Stop<CalcError>> {
        self.charge(1)?;
        let t = self.asof.clone();
        self.read_as(cell, fn_hash, t)
    }

    fn members(&mut self, slice: &SliceKey) -> Result<Vec<(Args, Version)>, Stop<CalcError>> {
        self.charge(1)?;
        let t = self.asof.clone();
        let Some((hash, _)) = testrun::binding_of(self.store, &self.overlay, &slice.name, &t)
            .map_err(|e| Stop::World(CalcError::Store(e)))?
        else {
            return Ok(Vec::new());
        };
        if let Some(e) = self.refusal(&slice.name, &slice.name) {
            return Err(Stop::World(e));
        }
        let b = self.compile(&slice.name, &hash).map_err(Stop::World)?;
        let members = if b.compiled.is_some() {
            // A computed function's slice: every cell of its extent, each evaluated, each with a value.
            self.each(slice, &eval::extent_cells(&b.function, slice).map_err(Stop::Code)?)?
        } else {
            self.own_list(&slice.name)?;
            // A slice read once per run is remembered (7a (iii)); its fuel is charged below, on every read.
            let key = format!("{slice:?}|{hash}");
            let found = match self.members.get(&key) {
                Some(m) => m.clone(),
                None => {
                    let f = b.function.clone();
                    let m = self.stored_members(slice, &hash, &f).map_err(Stop::World)?;
                    self.members.insert(key.clone(), m.clone());
                    m
                }
            };
            self.reads_list(key, &slice.name, &hash, found.iter().map(|(args, _)| args));
            found
        };
        self.charge(members.len() as u64)?;
        Ok(members)
    }

    fn members_at(&mut self, slice: &SliceKey, cells: &[Args]) -> Result<Vec<(Args, Version)>, Stop<CalcError>> {
        self.charge(1)?;
        if let Some(e) = self.refusal(&slice.name, &slice.name) {
            return Err(Stop::World(e));
        }
        let members = self.each(slice, cells)?;
        self.charge(members.len() as u64)?;
        Ok(members)
    }

    fn members_where(&mut self, slice: &SliceKey, value: &Scalar) -> Result<Vec<(Args, Version)>, Stop<CalcError>> {
        self.charge(1)?;
        let Some(cells) = self.cells_of(slice)? else { return Ok(Vec::new()) };
        let rows = Slice::by_value(cells, value.clone()).map_err(|e| Stop::World(store_err(e)))?;
        // The rows that once had the value are looked at too, and are no fuel; more than the fuel left is refused before.
        let left = FUEL.saturating_sub(self.used) as usize;
        match self.store.value_candidates(&rows, left.saturating_add(1)) {
            Ok(n) if n > left => return Err(Stop::World(CalcError::Budget)),
            Ok(_) | Err(datumesh_store::Error::Unsupported(_)) => {}
            Err(e) => return Err(Stop::World(store_err(e))),
        }
        let found = self.store.slice_values(&rows, &self.asof).map_err(|e| Stop::World(store_err(e)))?;
        let members = self.listed(&slice.name, &found).map_err(Stop::World)?;
        let key = format!("{slice:?}|{}|{value:?}", rows.fn_hash());
        self.reads_list(key, &slice.name, rows.fn_hash(), members.iter().map(|(args, _)| args));
        self.charge(members.len() as u64)?;
        Ok(members)
    }

    fn members_at_keys(
        &mut self,
        slice: &SliceKey,
        names: &[String],
        keys: &[Vec<Scalar>],
    ) -> Result<Vec<(Args, Version)>, Stop<CalcError>> {
        self.charge(1)?;
        let Some(cells) = self.cells_of(slice)? else {
            return if keys.is_empty() { Ok(Vec::new()) } else { Err(Stop::Code(Code::Absent)) };
        };
        let at = KeySet::new(names.iter().cloned(), keys.iter().cloned()).map_err(|e| Stop::World(store_err(e)))?;
        let found = self.store.slice_values_at(&cells, &at, &self.asof).map_err(|e| Stop::World(store_err(e)))?;
        if found.len() > FUEL.saturating_sub(self.used) as usize {
            return Err(Stop::World(CalcError::Budget));
        }
        // Those found are read, also when a key has none and the read fails.
        if self.reads.is_some() {
            let asof = self.asof.clone();
            for v in &found {
                self.reads_cell(&slice.name, cells.fn_hash(), &testrun::plain_args(&v.cell.args), &asof);
            }
        }
        // Every key has at least one cell with a value.
        let with: HashSet<Vec<Scalar>> = found.iter().filter_map(|v| at.key_of(&v.cell.args)).collect();
        if with.len() < at.len() {
            return Err(Stop::Code(Code::Absent));
        }
        let members = self.listed(&slice.name, &found).map_err(Stop::World)?;
        self.charge(members.len() as u64)?;
        Ok(members)
    }

    fn versions(&mut self, cell: &CellKey, from: &str, to: &str) -> Result<Vec<Version>, Stop<CalcError>> {
        self.charge(1)?;
        let t = self.asof.clone();
        let Some((hash, _)) = testrun::binding_of(self.store, &self.overlay, &cell.name, &t)
            .map_err(|e| Stop::World(CalcError::Store(e)))?
        else {
            return Err(Stop::Code(Code::Absent));
        };
        let id = testrun::cell_id(&cell.name, &hash, &cell.args);
        if let Some(e) = self.refusal(&cell.name, &id) {
            return Err(Stop::World(e));
        }
        let b = self.compile(&cell.name, &hash).map_err(Stop::World)?;
        if b.compiled.is_none() && self.current && self.inner.foreign.is_foreign(&cell.name) {
            self.ask_its_mesh(cell, &hash, &t)?;
        }
        if b.compiled.is_some() {
            return Err(Stop::World(CalcError::Unsupported(format!(
                "the versions of the computed function {} are not read by calc",
                cell.name
            ))));
        }
        self.reads_cell(&cell.name, &hash, &cell.args, &t);
        let members = self.store.versions_between(&id, from, to, &t).map_err(|e| Stop::World(store_err(e)))?;
        let mut out = Vec::with_capacity(members.len());
        for m in members {
            let r = Receipt::from_json(&m.receipt).map_err(|e| Stop::World(store_err(e)))?;
            self.tick().map_err(|_| Stop::World(CalcError::Budget))?;
            let trust = self.trust_of(&r);
            self.note(&cell.name, &cell.args, Some(&m.version.receipt_hash), &trust);
            out.push(Version {
                value: r.value().clone(),
                receipt_hash: m.version.receipt_hash,
                tx: m.version.tx,
                asof: m.version.asof,
            });
        }
        self.charge(out.len() as u64)?;
        Ok(out)
    }

    fn charge(&mut self, n: u64) -> Result<(), Code> {
        self.tick()?;
        self.used = self.used.saturating_add(n);
        if self.used > FUEL {
            return Err(Code::Budget);
        }
        Ok(())
    }

    fn asof(&mut self) -> Result<String, Stop<CalcError>> {
        Ok(self.asof.clone())
    }

    fn stopped(&mut self, text: &str) {
        self.said = Some(text.to_string());
    }

    fn blob(&mut self, sha256: &str, length: u64) -> Result<Option<Vec<u8>>, Stop<CalcError>> {
        let _ = length;
        let b = self.store.blob(sha256).map_err(|e| Stop::World(store_err(e)))?;
        Ok(b.map(|b| b.into_owned()))
    }
}

/// `{"outcome": ..., "error": <code>}` with `status`: a code the core's error vocabulary does not
/// carry (the formula's and the budget's), in the envelope of the other errors.
fn raw(status: u16, outcome: &str, code: &str) -> Reply {
    let body = Value::Object(vec![("outcome".into(), s(outcome)), ("error".into(), s(code))]);
    Reply::json(status, body.to_jcs(), Cache::NoStore)
}

/// The result types a body may have, in the order they are tried (see the define in `calc`).
const RESULT_TYPES: [&str; 5] = ["number", "string", "boolean", "date", "instant"];

/// The signature a body is defined against for a result of type `ty`: no arguments, no order.
fn placeholder_signature(ty: &str) -> Value {
    Value::Object(vec![
        ("args".into(), Value::Object(vec![])),
        ("order".into(), Value::Array(vec![])),
        ("returns".into(), Value::Object(vec![("type".into(), s(ty))])),
    ])
}

fn s(x: &str) -> Value {
    Value::String(x.to_string())
}

/// A `bad_request` reply with `code`.
fn bad(code: ErrorCode) -> Reply {
    envelope::bad_request_reply(code)
}

/// The reply of a formula code that ends a calculation: a fault as `not_covered` with its
/// `fault`, the budget as `E_EVAL_BUDGET`, anything else as an `error` with its code.
fn code_reply(c: Code) -> Reply {
    if c == Code::Budget {
        return budget_reply();
    }
    if c.is_fault() {
        if let Some(f) = Fault::from_code(c.as_str()) {
            return envelope::answer_reply(&Answer::not_covered().with_fault(f), Cache::NoStore);
        }
    }
    raw(500, "error", c.as_str())
}

/// `413` `E_TOO_LARGE`: the formula, or the request, is larger than the calculation takes.
pub(crate) fn too_large_reply() -> Reply {
    raw(413, "bad_request", "E_TOO_LARGE")
}

/// `E_EVAL_BUDGET`: the mesh's budget ran out; there is no job to wait for.
fn budget_reply() -> Reply {
    raw(503, "error", "E_EVAL_BUDGET")
}

impl Inner {
    /// `POST /x/calc` (Build 2 Part 3 addition): the value of the body's formula as of its asof (else
    /// the mesh's now), evaluated in a scope with its lineage. Nothing is written.
    pub(crate) fn calc(&self, body: &[u8], principal: Option<&Principal>) -> Reply {
        let current = json::parse(body).is_ok_and(|v| v.get("asof").is_none());
        self.whole(&self.now(), current, |now, _| self.calc_as_of(body, now, principal))
    }

    /// [`Inner::calc`], as of `now` when the body names no asof.
    fn calc_as_of(&self, body: &[u8], now: &str, principal: Option<&Principal>) -> Reply {
        let v = match json::parse(body) {
            Ok(v) => v,
            Err(e) => return bad(e.code()),
        };
        let Value::Object(members) = &v else { return bad(ErrorCode::Schema) };
        if members.iter().any(|(k, _)| !matches!(k.as_str(), "formula" | "asof" | "checks")) {
            return bad(ErrorCode::Schema);
        }
        let checks = match v.get("checks") {
            None => false,
            Some(Value::Bool(true)) => true,
            Some(_) => return bad(ErrorCode::Schema),
        };
        let Some(formula) = v.get("formula").and_then(Value::as_str) else { return bad(ErrorCode::Schema) };
        let asof = match v.get("asof") {
            None => None,
            Some(Value::String(a)) => Some(crate::instant::canonical_or_same(a, true)),
            Some(_) => return bad(ErrorCode::Schema),
        };
        if let Some(a) = &asof {
            if let Err(e) = datumesh_core::lexical::check_instant(a, "$") {
                return bad(e.code());
            }
        }
        if formula.len() > MAX_FORMULA {
            return too_large_reply();
        }
        let current = asof.is_none();
        let at = asof.unwrap_or_else(|| now.to_string());
        // The store's barrier first (second review B2): the body's reads wait for the writers in flight.
        if self.store.barrier().is_err() {
            return envelope::error_reply(ErrorCode::InputUnavailable);
        }
        let store: &(dyn Store + Send + Sync) = &*self.store;
        // The callees the body names are read in one pass (datumesh-formula 0.6.2's `read_names`): each name's
        // descriptor as of the asof is read once, so a positional read binds by the callee's declared order (SPEC
        // 15.5). A name with no binding (a class, or a function the store does not hold) is left out, and the define
        // refuses it as before; an `@alias` is left to the define too.
        let callees = Callers::of_store(store);
        let mut found: Vec<(String, Value)> = Vec::new();
        if let Ok(names) = read_names(formula) {
            for fq in names.iter().filter(|n| !n.starts_with('@')) {
                if current {
                    self.foreign.renew_name(fq);
                }
                match Callees::callee(&callees, fq, &at) {
                    Ok(Some(c)) => found.push((fq.clone(), c.descriptor)),
                    Ok(None) => {}
                    Err(_) => return envelope::error_reply(ErrorCode::InputUnavailable),
                }
            }
        }
        // The body's result type is not known before it is checked, and the define checks it against the signature it
        // is given (E_FORMULA_RETURN_TYPE otherwise). So the body is defined against each result type in turn, a number
        // first (as before); the first that the body satisfies is its type. Any other refusal is the answer.
        let mut compiled: Option<Compiled> = None;
        let mut first_refusal: Option<datumesh_formula::Error> = None;
        let mut held: Option<Env> = None;
        for ty in RESULT_TYPES {
            let sig = match Signature::from_value(&placeholder_signature(ty)) {
                Ok(sig) => sig,
                Err(_) => return envelope::error_reply(ErrorCode::EvalUnavailable),
            };
            let env = match &mut held {
                Some(env) => {
                    env.signature = sig;
                    env
                }
                None => {
                    let mut env = Env::new(&format!("{}/calc", self.config.host), sig);
                    for (name, descriptor) in &found {
                        if env.add_function(name, descriptor).is_err() {
                            return envelope::error_reply(ErrorCode::InputUnavailable);
                        }
                    }
                    // How the objects of the classes read are listed, as a definition has it (SPEC 15.13, 16.1).
                    if add_object_lists(&mut env, &callees, &at).is_err() {
                        return envelope::error_reply(ErrorCode::InputUnavailable);
                    }
                    held.insert(env)
                }
            };
            match define(formula, env) {
                Ok(c) => {
                    compiled = Some(c);
                    break;
                }
                Err(e) if e.code == Code::ReturnType => {
                    first_refusal.get_or_insert(e);
                }
                Err(e) => return raw(400, "bad_request", e.code.as_str()),
            }
        }
        let Some(compiled) = compiled else {
            let code = first_refusal.map_or(Code::ReturnType, |e| e.code);
            return raw(400, "bad_request", code.as_str());
        };
        // The body as a function with no arguments and the inferred return type.
        let descriptor = Value::Object(vec![
            ("code".into(), Value::Object(vec![("body".into(), s(&compiled.body)), ("lang".into(), s("formula"))])),
            ("inputs".into(), Value::Array(compiled.inputs.iter().map(|i| s(i)).collect())),
            (
                "signature".into(),
                Value::Object(vec![
                    ("args".into(), Value::Object(vec![])),
                    ("order".into(), Value::Array(vec![])),
                    ("returns".into(), Value::Object(vec![("type".into(), s(compiled.returns.ty.as_str()))])),
                ]),
            ),
        ]);
        let function = match Function::from_value(&descriptor) {
            Ok(f) => f,
            Err(_) => return envelope::error_reply(ErrorCode::EvalUnavailable),
        };
        let mut run = Run::new(self, store, &at, current, principal);
        run.reads = checks.then(Reads::default);
        let answer = eval::evaluate(&compiled, &function, &Args::new(), &at, &mut run);
        self.foreign.look_ahead(|ahead| {
            let mut run = Run::new(self, store, ahead, false, principal);
            drop(eval::evaluate(&compiled, &function, &Args::new(), ahead, &mut run));
        });
        match answer {
            Ok(o) => {
                let mut out = vec![
                    ("outcome".into(), s("calculation")),
                    ("kind".into(), s("calculation")),
                    ("value".into(), s(o.value.lexical())),
                    ("type".into(), s(compiled.returns.ty.as_str())),
                ];
                if let Some(u) = &compiled.returns.unit {
                    out.push(("unit".into(), s(u)));
                }
                out.push(("formula".into(), s(formula)));
                out.push(("canonical".into(), s(&compiled.ast.print())));
                out.push(("asof".into(), s(&at)));
                let lineage = run
                    .lineage
                    .iter()
                    .map(|e| {
                        let args = e.args.iter().map(|(k, v)| (k.clone(), s(v.lexical()))).collect();
                        Value::Object(vec![
                            ("call".into(), s(&e.call)),
                            ("args".into(), Value::Object(args)),
                            ("receipt".into(), e.receipt.as_deref().map_or(Value::Null, s)),
                            ("publisher".into(), s(&e.publisher)),
                            ("trust".into(), s(&e.trust)),
                        ])
                    })
                    .collect();
                out.push(("lineage".into(), Value::Array(lineage)));
                // It is no method, and has the checks of what it reads (16.10).
                if let Some(reads) = &run.reads {
                    let said = self.checks_of(Figure::Reads(&reads.cells), &at, current, principal);
                    out.push(("checks".into(), said.to_value()));
                }
                Reply::json(200, Value::Object(out).to_jcs(), Cache::NoStore)
            }
            Err(Stop::Code(Code::Stop)) => {
                // The formula asked is no cell: its own stop has the text alone.
                let said = match run.said.take() {
                    Some(text) => Stopped::new(&text).ok(),
                    None => run.stop.take(),
                };
                match said {
                    Some(said) => {
                        let a = Answer::stopped(self.told_to(said, principal).0);
                        envelope::answer_reply(&a, Cache::NoStore)
                    }
                    None => envelope::error_reply(ErrorCode::EvalUnavailable),
                }
            }
            Err(Stop::Code(c)) => code_reply(c),
            Err(Stop::World(e)) => match e {
                CalcError::Budget => budget_reply(),
                CalcError::Cycle(path) => self.cycle_reply(&path, Some(&at), None),
                CalcError::Refused(r) => r,
                CalcError::Foreign(e) => self.foreign_reply(&e, principal),
                CalcError::Depth => envelope::error_reply(ErrorCode::EvalUnavailable),
                CalcError::Unsupported(m) | CalcError::Store(m) => {
                    tracing::warn!(error = %m, "calc: the calculation could not be made");
                    envelope::error_reply(ErrorCode::EvalUnavailable)
                }
            },
        }
    }
}
