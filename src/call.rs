//! What a request names: a cell URI's `<rest>` (SPEC 5.3) or a call (SPEC 5.8), resolved to
//! one canonical reference, pinned to a function hash or not (spec-0.4.2).
//!
//! # The forms `/cell` accepts
//!
//! * **A cell URI's rest**, byte for byte (SPEC 5.3):
//!   `/cell/ecb.europa.eu/fx_rate?base=EUR&date=2024-03-15&quote=USD`, then optionally
//!   `&fn_hash=<64 hex digits>` (a pin, 5.1) and `&asof=<instant>`. It is parsed by the core's
//!   `parse_reference` against the signature of the function the pin names, or else the one
//!   the name is bound to as of that asof (or now), so every code of SPEC 5.4 is reported as it
//!   defines.
//! * **A call** (5.8), percent-encoded as any URL path is
//!   (`/cell/rates.example.org/fx_rate(%22EUR%22,%20%22USD%22,%202024-03-15)`), with an optional
//!   query `?asof=<instant>` and nothing else: a read of the formula dialect whose arguments
//!   are literals, the callee a full name or an `@alias` of the configured map, optionally
//!   pinned (`name@<fn_hash>(...)`). It is parsed by the formula crate's
//!   `datumesh_formula::call::parse_call` in 5.8's order and codes, written as its cell URI and
//!   resolved as above: a call and its URI are one request.
//!
//!   Since 0.2.2 (spec-0.5.0, 5.8, 16.3, 16.7) the call is also a **method call**
//!   (`N(keys).m(args)`, the same request as the plain read `N/m(keys, args)`), takes **unquoted
//!   values** by the position's type, **labels** (`N[label]`, through the class's `lookup`), the
//!   `asof` **default** (the call's `asof`, or the mesh's now, in the cell URI) and a **bare name**
//!   through the alias map. What it resolved is [`Target::resolved`], the answer's `resolved`
//!   (5.5). A key not canonical under its normalisation is `E_KEY_NORMALISATION`, a malformed
//!   encoding `E_KEY_ENCODING` (both `bad_request`). Not accepted: expressions, ranges or units
//!   (`E_PARSE_URI`).
//!
//! At `/cell` and `/slice` either form may end in `dm_checks=1`, the last parameter of its query ([`split_checks`], 16.10):
//! it is taken off before the rest is read.
//!
//! An unbound name (or alias) is `not_covered` with `E_NAME_UNBOUND`
//! ([`Rejection::Error`]`(ErrorCode::NameUnbound)`, which the mesh answers so); a pin no
//! descriptor of the mesh has is a plain `not_covered` ([`Rejection::NotCovered`]); a slice
//! marker at `/cell` is `E_SLICE_AT_CELL`.

use std::collections::BTreeMap;
use std::sync::Arc;

use datumesh_core::json::Value;
use datumesh_core::{
    format_reference, lexical, parse_reference, Arg, Args, Cell, CellRef, ClassDescriptor, ErrorCode,
    FunctionDescriptor, Reference, Resolved, Scalar,
};

/// A function bound to a name as of an instant.
#[derive(Clone, Debug)]
pub struct Bound {
    /// The function hash.
    pub fn_hash: String,
    /// When the binding began.
    pub since: String,
    /// The descriptor.
    pub descriptor: Arc<FunctionDescriptor>,
    /// The descriptor's signature as JSON (what `parse_uri` reads).
    pub signature: Arc<Value>,
}

impl Bound {
    /// A binding of `fn_hash` since `since` to `descriptor`.
    pub fn new(fn_hash: impl Into<String>, since: impl Into<String>, descriptor: Arc<FunctionDescriptor>) -> Bound {
        let signature = Arc::new(descriptor.signature.to_value());
        Bound { fn_hash: fn_hash.into(), since: since.into(), descriptor, signature }
    }
}

/// A class name's binding as of an instant (spec-0.5.0, 9.7): the class hash and the
/// flattened descriptor.
#[derive(Clone, Debug)]
pub struct BoundClass {
    /// The class hash.
    pub class_hash: String,
    /// When the binding began.
    pub since: String,
    /// The flattened class descriptor.
    pub descriptor: Arc<ClassDescriptor>,
}

/// Where names are looked up: the mesh's store (and, for names under other hosts, the
/// cross-mesh resolver in front of it).
pub trait Bindings {
    /// The binding of `fn_name` as of `asof`; `Ok(None)` when it has none. An `Err` is the
    /// code of an `error` envelope (the store or another mesh failed).
    fn binding(&self, fn_name: &str, asof: &str) -> Result<Option<Arc<Bound>>, ErrorCode>;

    /// A target resolved before for the cell URI rest `rest` under function hash `fn_hash`
    /// (parsing depends on nothing else). Provided: none.
    fn cached(&self, fn_hash: &str, rest: &str) -> Option<Arc<Target>> {
        let _ = (fn_hash, rest);
        None
    }

    /// Remembers a resolved target for [`Bindings::cached`]. Provided: nothing.
    fn remember(&self, rest: &str, target: &Arc<Target>) {
        let _ = (rest, target);
    }

    /// The descriptor whose function hash is `fn_hash` (a pin, spec-0.4.2), as a binding of
    /// no time (`since` empty); `Ok(None)` when the mesh has none. Provided: none.
    fn pinned(&self, fn_hash: &str) -> Result<Option<Arc<Bound>>, ErrorCode> {
        let _ = fn_hash;
        Ok(None)
    }

    /// The listing of `name`, a name of another mesh that this mesh lists (CONTRACT-http-listing L6). Provided: none, so no
    /// listed name is found; the mesh's own bindings look it up, and a batch's memo remembers each lookup (N2).
    fn listing(&self, name: &str) -> Result<Option<datumesh_store::Listing>, crate::listing::ListingError> {
        let _ = name;
        Ok(None)
    }

    /// The fully qualified name an alias (without `@`) stands for. Provided: none.
    fn alias(&self, alias: &str) -> Option<String> {
        let _ = alias;
        None
    }

    /// The class `name` is bound to as of `asof` (spec-0.5.0, 9.7, 16.3); `Ok(None)` when it is
    /// not a class (a function name, or unbound). Provided: none.
    fn class(&self, name: &str, asof: &str) -> Result<Option<Arc<BoundClass>>, ErrorCode> {
        let _ = (name, asof);
        Ok(None)
    }

    /// The instant of the alias snapshot [`Bindings::alias`] answers from, for `resolved.aliases_tx`
    /// (16.7); `None` when there is none (the configured map has no snapshot). Provided: none.
    fn aliases_tx(&self) -> Option<String> {
        None
    }

    /// The key encoding the lookup method of class `class` maps `label` to as of `asof`
    /// (16.7, D93): the value of the cell `<class>/<lookup>(label: ...)`. `Ok(None)` when the
    /// class has no lookup or the cell has no value. Provided: none.
    fn lookup(&self, class: &str, label: &str, asof: &str) -> Result<Option<String>, ErrorCode> {
        let _ = (class, label, asof);
        Ok(None)
    }

    /// The first name the class hash is bound to as of `asof` (K5, the classes round): the name that
    /// names the defining class of an inherited method, as `super` names its parent (16.3). Provided: none.
    fn class_name_of(&self, class_hash: &str, asof: &str) -> Result<Option<String>, ErrorCode> {
        let _ = (class_hash, asof);
        Ok(None)
    }

    /// The flattened class descriptor held under this class hash, bound or not (K5). Provided: none.
    fn class_by_hash(&self, class_hash: &str) -> Result<Option<ClassDescriptor>, ErrorCode> {
        let _ = class_hash;
        Ok(None)
    }

    /// The key encoding a chain's cell holds as of `asof` (K10, the classes round): the value of the cell
    /// `cell` (computed or stored), `None` when it has no value then. Provided: none.
    fn chain(&self, cell: &CellRef, asof: &str) -> Result<Option<String>, ErrorCode> {
        let _ = (cell, asof);
        Ok(None)
    }

    /// [`Bindings::lookup`] for a read a request makes inside it: `current` when the request named no
    /// asof (`asof` is then its arrival), so the read is current; a named past asof stores nothing (G10).
    /// Provided: the plain lookup.
    fn lookup_read(&self, class: &str, label: &str, asof: &str, current: bool) -> Result<Option<String>, ErrorCode> {
        let _ = current;
        self.lookup(class, label, asof)
    }

    /// [`Bindings::chain`] for a read a request makes inside it (G10, as [`Bindings::lookup_read`]).
    /// Provided: the plain chain.
    fn chain_read(&self, cell: &CellRef, asof: &str, current: bool) -> Result<Option<String>, ErrorCode> {
        let _ = current;
        self.chain(cell, asof)
    }
}

/// A request resolved to its cell (or slice, at `/slice`).
#[derive(Clone, Debug)]
pub struct Target {
    /// The canonical cell URI, `asof` included when the request had one.
    pub uri: String,
    /// The reference (`asof` included).
    pub reference: CellRef,
    /// The cell, with the function hash the name is bound to as of the asof.
    pub cell: Cell,
    id: std::sync::OnceLock<String>,
    key: std::sync::OnceLock<String>,
    /// The binding (for a pinned request, the pinned descriptor).
    pub bound: Arc<Bound>,
    /// The pin (spec-0.4.2): the function hash the request named, if it named one.
    pub pin: Option<String>,
    /// What the request resolved (spec-0.5.0, 5.5, 16.7): an alias, a method, a default or a
    /// label; none for a plain or pinned call of a full name and for a cell URI.
    pub resolved: Option<Resolved>,
    /// Whether the request asks for the checks beside the figure (16.10).
    pub(crate) checks: bool,
}

impl Target {
    /// The target of a member of this slice: the same function, pin and asof, with every argument given.
    pub(crate) fn member(&self, args: datumesh_core::Args) -> Target {
        let mut named = self.pinned_reference();
        named.args = args.clone();
        Target {
            uri: datumesh_core::format_reference(&named),
            reference: CellRef { args: args.clone(), ..self.reference.clone() },
            cell: Cell { args, ..self.cell.clone() },
            id: std::sync::OnceLock::new(),
            key: std::sync::OnceLock::new(),
            bound: self.bound.clone(),
            pin: self.pin.clone(),
            resolved: None,
            checks: self.checks,
        }
    }

    /// The function's fully qualified name.
    pub fn fn_name(&self) -> String {
        format!("{}/{}", self.reference.ns, self.reference.fn_name)
    }

    /// The cell's id (SPEC 4.4), computed once.
    pub fn cell_id(&self) -> &str {
        self.id.get_or_init(|| self.cell.id())
    }

    /// The cell's key: its function hash and its URI without `asof` (computed once).
    pub fn cell_key(&self) -> &str {
        self.key.get_or_init(|| {
            let rest = self.rest();
            let base = match self.asof() {
                Some(a) => &rest[..rest.len() - a.len() - "asof=".len() - 1],
                None => rest,
            };
            format!("{} {}", self.bound.fn_hash, base)
        })
    }

    /// The reference with its pin (spec-0.4.2): what the request denotes.
    pub fn pinned_reference(&self) -> Reference {
        let mut r = Reference::from(self.reference.clone());
        r.fn_hash = self.pin.clone();
        r
    }

    /// The requested asof, if any.
    pub fn asof(&self) -> Option<&str> {
        self.reference.asof.as_deref()
    }

    /// The cell URI's `<rest>` (SPEC 5.3), without `cell://`.
    pub fn rest(&self) -> &str {
        &self.uri["cell://".len()..]
    }

    /// The rest with `asof` set to `asof` (replacing one there).
    pub fn rest_asof(&self, asof: &str) -> String {
        let rest = self.rest();
        let base = match self.reference.asof.as_deref() {
            // `asof` is the last parameter of a canonical URI.
            Some(a) => &rest[..rest.len() - a.len() - "asof=".len() - 1],
            None => rest,
        };
        let sep = if base.contains('?') { '&' } else { '?' };
        format!("{base}{sep}asof={asof}")
    }
}

/// Why a request names no cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// `bad_request` with this code.
    BadRequest(ErrorCode),
    /// `not_covered`: the mesh does not serve the function (a pin no descriptor of it has).
    NotCovered,
    /// `error` with this code: looking the name up failed. `ErrorCode::NameUnbound` stands
    /// for an unbound name, answered `not_covered` with that code (spec-0.4.2; this enum is
    /// exhaustive, so 0.1.1 gives that case no variant of its own).
    Error(ErrorCode),
}

thread_local! {
    /// The fault of the last request on this thread that was `not_covered` with one (K10, the classes round): a
    /// chained request's link read a key the method's classes do not hold (`E_FORMULA_DISPATCH_KEY`). [`Rejection`] is
    /// `not_covered` without it; the mesh takes it with [`take_fault`] when it answers the rejection.
    static CALL_FAULT: std::cell::Cell<Option<datumesh_core::Fault>> = const { std::cell::Cell::new(None) };
}

/// The fault the last `not_covered` rejection of this thread carries, if any (taken: it is given once).
pub(crate) fn take_fault() -> Option<datumesh_core::Fault> {
    CALL_FAULT.with(|f| f.take())
}

thread_local! {
    /// What a cell that stopped said, read as a link of the last request's chain or as its lookup (SPEC 15.12): the call then
    /// names no cell, and the answer is that stop.
    static CALL_STOP: std::cell::RefCell<Option<datumesh_core::Stopped>> = const { std::cell::RefCell::new(None) };
}

/// Records that a cell read to resolve this thread's request stopped.
pub(crate) fn set_stop(said: datumesh_core::Stopped) {
    CALL_STOP.with(|s| *s.borrow_mut() = Some(said));
}

/// The stop met in resolving this thread's request, if any (taken: given once).
pub(crate) fn take_stop() -> Option<datumesh_core::Stopped> {
    CALL_STOP.with(|s| s.borrow_mut().take())
}

/// A cell's canonical call (16.7), as `resolved.call` writes it: the `cell` of a stop (5.5).
pub(crate) fn canonical_call(name: &str, args: &Args) -> String {
    let args: Vec<String> = args
        .iter()
        .map(|(k, a)| match a {
            Arg::Value(v @ (Scalar::String(_) | Scalar::Blob(_))) => {
                format!("{k}: \"{}\"", v.lexical().replace('"', "\"\""))
            }
            Arg::Value(v) => format!("{k}: {}", v.lexical()),
            Arg::Slice => format!("{k}: *"),
        })
        .collect();
    format!("{name}({})", args.join(", "))
}

thread_local! {
    /// The reason of a label whose lookup cell is withdrawn (R1, SPEC 16.7), set by the lookup of this thread's request.
    static LABEL_WITHDRAWN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Records that a label of the request is withdrawn, with its reason (the lookup cell's withdrawal).
pub(crate) fn set_label_withdrawn(reason: String) {
    LABEL_WITHDRAWN.with(|l| *l.borrow_mut() = Some(reason));
}

/// The reason of the withdrawn label of this thread's request, if one was looked up (taken: given once).
pub(crate) fn take_label_withdrawn() -> Option<String> {
    LABEL_WITHDRAWN.with(|l| l.borrow_mut().take())
}

/// Whether `rest` (the text after `/cell/`, query included, as received) is a call rather
/// than a cell URI's rest: its path (before the first `?`) has a `(` or a `%`, or starts with
/// `@`, none of which a cell URI's path (namespace and name) has.
pub fn is_call(rest: &str) -> bool {
    let path = rest.split('?').next().unwrap_or("");
    path.contains('(') || path.contains('%') || path.starts_with('@')
}

/// The parameter with which a request at `/cell` and `/slice` asks for the checks beside the figure (SPEC 16.10).
const CHECKS: &str = "dm_checks=1";

/// `rest` without `dm_checks=1` as the last parameter of its query, and whether it was there (SPEC 16.10): it belongs to the
/// request, not to the cell URI. With another value or at another place it stays, and is refused as any `dm_` name is.
/// Provisional.
pub fn split_checks(rest: &str) -> (&str, bool) {
    let taken = rest.strip_suffix(CHECKS).and_then(|r| match r.strip_suffix('?') {
        Some(path) => Some(path),
        None => r.strip_suffix('&').filter(|r| r.contains('?')),
    });
    match taken {
        Some(asked) => (asked, true),
        None => (rest, false),
    }
}

/// `rest` (or a URL) with `dm_checks=1` as the last parameter of its query (SPEC 16.10). Provisional.
pub fn with_checks(rest: &str) -> String {
    let sep = if rest.contains('?') { '&' } else { '?' };
    format!("{rest}{sep}{CHECKS}")
}

/// The code of the refusal of `rest` for `dm_checks=1` where nothing takes it off: a call's query takes an `asof` alone
/// (5.8), and a cell URI's argument may not have the name (2.4). Provisional.
pub fn reserved_code(rest: &str) -> ErrorCode {
    if is_call(rest) {
        ErrorCode::ParseUri
    } else {
        ErrorCode::CanonArgName
    }
}

/// The canonical instant of an `asof` as a request may write it (a date is the end of that day); any other text as it is.
/// Provisional.
pub fn canonical_asof(text: &str) -> String {
    crate::instant::canonical_or_same(text, true)
}

/// [`resolve`] of a request that may ask for the checks: the target says whether it does.
pub(crate) fn resolve_asking(
    rest: &str,
    now: &str,
    aliases: &BTreeMap<String, String>,
    bindings: &dyn Bindings,
    slice: bool,
) -> Result<Arc<Target>, Rejection> {
    let (rest, checks) = split_checks(rest);
    let target = resolve(rest, now, aliases, bindings, slice)?;
    if !checks {
        return Ok(target);
    }
    // The target may be the cache's, which knows nothing of who asked.
    let mut target = (*target).clone();
    target.checks = true;
    Ok(Arc::new(target))
}

/// Resolves a request: a call or a cell URI's rest (see the module documentation). `now` is
/// the asof used to look the name up when the request has none. `slice` allows `*` (and
/// requires one).
pub fn resolve(
    rest: &str,
    now: &str,
    aliases: &BTreeMap<String, String>,
    bindings: &dyn Bindings,
    slice: bool,
) -> Result<Arc<Target>, Rejection> {
    // The accepted forms of an as-of (instant.rs, CONTRACT-protocol-part1 H3) are read as their canonical instant.
    let rest = crate::instant::in_query(rest);
    take_stop();
    if is_call(&rest) {
        resolve_call(&rest, now, aliases, bindings, slice)
    } else {
        resolve_uri(&rest, now, bindings, slice)
    }
}

/// The parameters of a URI's query, split leniently (for the asof, the pin and a synthetic
/// signature; `parse_reference` checks them properly).
fn params(query: &str) -> Vec<(&str, &str)> {
    if query.is_empty() {
        return vec![];
    }
    query.split('&').map(|p| p.split_once('=').unwrap_or((p, ""))).collect()
}

/// The codes `parse_reference` reports before it reads the signature, or independently of
/// the arguments' types: what a URI whose function the mesh does not know can still be
/// refused with.
fn structural(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::ParseUri
            | ErrorCode::CanonName
            | ErrorCode::CanonArgName
            | ErrorCode::CanonArgDuplicate
            | ErrorCode::CanonArgOrder
            | ErrorCode::CanonPercent
            | ErrorCode::CanonInstant
            | ErrorCode::CanonHex
    )
}

/// Resolves a cell URI's rest.
pub fn resolve_uri(rest: &str, now: &str, bindings: &dyn Bindings, slice: bool) -> Result<Arc<Target>, Rejection> {
    let (path, query) = match rest.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (rest, None),
    };
    let ps = params(query.unwrap_or(""));
    // The asof the name is looked up at: the last parameter's, when it is an instant; the pin,
    // the last remaining one's when it is named fn_hash and is 64 lowercase hex digits.
    let mut rest_ps: &[(&str, &str)] = &ps;
    let mut asof = now;
    if let Some((("asof", v), before)) = rest_ps.split_last() {
        if lexical::check_instant(v, "$").is_ok() {
            asof = v;
        }
        rest_ps = before;
    }
    let pin = match rest_ps.last() {
        Some(("fn_hash", v)) if lexical::check_hex(v, 64, "$").is_ok() => Some(v.to_string()),
        _ => None,
    };
    let name_ok = lexical::check_function_name(path, "$").is_ok() && !path.contains('#');
    let bound = match (&pin, name_ok) {
        (Some(p), true) => bindings.pinned(p).map_err(Rejection::Error)?,
        (None, true) => bindings.binding(path, asof).map_err(Rejection::Error)?,
        (_, false) => None,
    };
    if let Some(b) = &bound {
        if let Some(t) = bindings.cached(&b.fn_hash, rest) {
            if t.reference.args.values().any(|a| matches!(a, Arg::Slice)) == slice {
                return Ok(t);
            }
        }
    }
    let uri = format!("cell://{rest}");
    let Some(bound) = bound else {
        // No function to parse against: report what the URI's form alone shows (every
        // argument read as a string), else not_covered: the name unbound, or the pin unknown.
        let mut sig = Vec::new();
        for (name, _) in &ps {
            if *name != "asof" && *name != "fn_hash" {
                sig.push((name.to_string(), Value::Object(vec![("type".into(), Value::String("string".into()))])));
            }
        }
        let signature = Value::Object(vec![("args".into(), Value::Object(sig))]);
        // A function name core refuses (2.2, 2.3: a segment or the whole name over its limit, a name
        // that is not canonical) is answered with core's canonical code (spec-0.6.1, 5.4).
        let name_error = if path.contains('#') { None } else { lexical::check_function_name(path, "$").err() };
        return match parse_reference(&uri, &signature) {
            Err(e) if structural(e.code()) => Err(Rejection::BadRequest(e.code())),
            _ if name_error.is_some() => {
                Err(Rejection::BadRequest(name_error.map_or(ErrorCode::CanonName, |e| e.code())))
            }
            _ if pin.is_some() || !name_ok => Err(Rejection::NotCovered),
            _ => Err(Rejection::Error(ErrorCode::NameUnbound)),
        };
    };
    let reference = parse_reference(&uri, &bound.signature).map_err(|e| {
        if crate::envelope::is_request_code(e.code()) {
            Rejection::BadRequest(e.code())
        } else {
            Rejection::Error(ErrorCode::EvalUnavailable)
        }
    })?;
    let has_slice = reference.args.values().any(|a| matches!(a, Arg::Slice));
    if has_slice && !slice {
        return Err(Rejection::BadRequest(ErrorCode::SliceAtCell));
    }
    if !has_slice && slice {
        // A cell at the slice endpoint: the request names no slice.
        return Err(Rejection::BadRequest(ErrorCode::ParseUri));
    }
    let cell = Cell {
        ns: reference.ns.clone(),
        fn_name: reference.fn_name.clone(),
        fn_hash: bound.fn_hash.clone(),
        args: reference.args.clone(),
    };
    let pin = reference.fn_hash.clone();
    let cell_ref = CellRef { ns: reference.ns, fn_name: reference.fn_name, args: reference.args, asof: reference.asof };
    // format(parse(uri)) = uri (SPEC 5.4): the accepted URI is the canonical one.
    let t = Arc::new(Target {
        uri,
        reference: cell_ref,
        cell,
        id: std::sync::OnceLock::new(),
        key: std::sync::OnceLock::new(),
        bound,
        pin,
        resolved: None,
        checks: false,
    });
    bindings.remember(rest, &t);
    Ok(t)
}

/// Percent-decodes a URL path (any `%XX`, either case; the result must be UTF-8).
pub(crate) fn url_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// [`Bindings`] as the formula crate's call environment: aliases from the mesh's map, names as
/// of the call's asof (or now), descriptors by pin.
struct Env<'a> {
    bindings: &'a dyn Bindings,
    aliases: &'a BTreeMap<String, String>,
    now: &'a str,
    /// The request named no asof: its reads are current (G10).
    current: bool,
}

impl datumesh_formula::call::CallEnv for Env<'_> {
    fn alias(&self, alias: &str) -> Result<Option<String>, String> {
        Ok(self.aliases.get(alias).cloned().or_else(|| self.bindings.alias(alias)))
    }
    fn bound(&self, name: &str, asof: Option<&str>) -> Result<Option<FunctionDescriptor>, String> {
        match self.bindings.binding(name, asof.unwrap_or(self.now)) {
            Ok(b) => Ok(b.map(|b| (*b.descriptor).clone())),
            Err(c) => Err(c.as_str().to_string()),
        }
    }
    fn pinned(&self, fn_hash: &str) -> Result<Option<FunctionDescriptor>, String> {
        match self.bindings.pinned(fn_hash) {
            Ok(b) => Ok(b.map(|b| (*b.descriptor).clone())),
            Err(c) => Err(c.as_str().to_string()),
        }
    }
    fn bound_class(&self, name: &str, asof: Option<&str>) -> Result<Option<ClassDescriptor>, String> {
        match self.bindings.class(name, asof.unwrap_or(self.now)) {
            Ok(c) => Ok(c.map(|c| (*c.descriptor).clone())),
            Err(c) => Err(c.as_str().to_string()),
        }
    }
    fn aliases_tx(&self) -> Result<Option<String>, String> {
        Ok(self.bindings.aliases_tx())
    }
    fn now(&self) -> Result<Option<String>, String> {
        Ok(Some(self.now.to_string()))
    }
    fn lookup(&self, class: &str, label: &str, asof: &str) -> Result<Option<String>, String> {
        self.bindings.lookup_read(class, label, asof, self.current).map_err(|c| c.as_str().to_string())
    }
    fn class_name_of(&self, class_hash: &str, asof: Option<&str>) -> Result<Option<String>, String> {
        self.bindings.class_name_of(class_hash, asof.unwrap_or(self.now)).map_err(|c| c.as_str().to_string())
    }
    fn class_descriptor_of(&self, class_hash: &str, _asof: Option<&str>) -> Result<Option<ClassDescriptor>, String> {
        self.bindings.class_by_hash(class_hash).map_err(|c| c.as_str().to_string())
    }
    fn chain(&self, cell: &CellRef, asof: &str) -> Result<Option<String>, String> {
        self.bindings.chain_read(cell, asof, self.current).map_err(|c| c.as_str().to_string())
    }
}

/// The most methods a chained call names (R11): its links after the first call.
const MAX_CHAIN_LINKS: usize = 8;

/// The links of a call's chain: the `.` at the top level after its first bracketed group (a name's own dots come before it;
/// a quoted label or an argument's text has none that count).
fn chain_links(text: &str) -> usize {
    let (mut depth, mut quoted, mut seen_group, mut links) = (0i32, false, false, 0usize);
    for c in text.chars() {
        if quoted {
            quoted = c != '"';
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    seen_group = true;
                }
            }
            '.' if depth == 0 && seen_group => links += 1,
            _ => {}
        }
    }
    links
}

/// Whether a call's reads are current: it names no asof (a request naming one, past or future, stores
/// nothing; G10, second review B1).
pub(crate) fn is_current(query: Option<&str>) -> bool {
    !query.is_some_and(|q| q.split('&').any(|p| p.starts_with("asof=")))
}

/// Resolves a call (SPEC 5.8).
pub fn resolve_call(
    rest: &str,
    now: &str,
    aliases: &BTreeMap<String, String>,
    bindings: &dyn Bindings,
    slice: bool,
) -> Result<Arc<Target>, Rejection> {
    let (path, query) = match rest.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (rest, None),
    };
    let mut text = url_decode(path).ok_or(Rejection::BadRequest(ErrorCode::CanonPercent))?;
    if let Some(q) = query {
        text.push('?');
        text.push_str(q);
    }
    // At most 8 methods in a chain (R11): each link is a `.` after the first call's own brackets.
    if chain_links(&text) > MAX_CHAIN_LINKS {
        return Err(Rejection::BadRequest(ErrorCode::ParseUri));
    }
    // A call that names no asof is current: its links and lookups are (G10).
    let current = is_current(query);
    let env = Env { bindings, aliases, now, current };
    CALL_FAULT.with(|f| f.set(None));
    take_stop();
    LABEL_WITHDRAWN.with(|l| *l.borrow_mut() = None);
    let call = datumesh_formula::call::parse_call(text.trim_start(), &env).map_err(|e| match e {
        datumesh_formula::call::CallError::Code("E_FORMULA_DISPATCH_KEY", _) => {
            CALL_FAULT.with(|f| f.set(Some(datumesh_core::Fault::DispatchKey)));
            Rejection::NotCovered
        }
        datumesh_formula::call::CallError::Code(c, _) => match ErrorCode::from_code(c) {
            Some(ErrorCode::NameUnbound) => Rejection::Error(ErrorCode::NameUnbound),
            Some(ErrorCode::FnUnavailable) => Rejection::NotCovered,
            Some(code) if crate::envelope::is_request_code(code) => Rejection::BadRequest(code),
            _ => Rejection::BadRequest(ErrorCode::ParseUri),
        },
        datumesh_formula::call::CallError::Env(m) => {
            Rejection::Error(ErrorCode::from_code(&m).unwrap_or(ErrorCode::InputUnavailable))
        }
        _ => Rejection::Error(ErrorCode::EvalUnavailable),
    })?;
    let uri = call.uri();
    if !slice && call.cell.args.values().any(|a| matches!(a, Arg::Slice)) {
        return Err(Rejection::BadRequest(ErrorCode::SliceAtCell));
    }
    let target = resolve_uri(&uri["cell://".len()..], now, bindings, slice)?;
    match call.resolved {
        // The target may come from the cache: the clone carries what this request resolved, and is
        // not cached.
        Some(r) => {
            let mut t = (*target).clone();
            t.resolved = Some(r);
            Ok(Arc::new(t))
        }
        None => Ok(target),
    }
}

/// The URI of a reference with its pin (core's `format_reference`).
pub fn format_pinned(reference: &Reference) -> String {
    format_reference(reference)
}
