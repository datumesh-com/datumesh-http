//! `check-figures`: whether the figures a store holds are what its recorded cells give (`datumesh-mesh check-figures`, and
//! datumesh-local's command). Provisional.
//!
//! The work on each figure is the engine's ([`Engine::check_figures`]): once as a new process would answer it, once worked out
//! anew with nothing held read. Here the held figures are listed, a sample is drawn that leans to the shapes in which such
//! faults have been found, and what was found is told. Nothing is written.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

use datumesh_core::json::{self, Value};
use datumesh_core::{format_uri, Cell, CellRef, ErrorCode, FunctionDescriptor, Receipt, Scalar};
use datumesh_engine::{CheckedFigure, Engine, EngineError, Outcome};
use datumesh_store::Store;

/// The figures looked at when no number is given.
pub const SAMPLE: usize = 100;
/// The held figures listed at once.
const PAGE: usize = 10_000;
/// The figures given to the engine at once: what one has worked out the next ones read.
const BATCH: usize = 50;
/// How many figures up from recorded cells count as many.
const HIGH: usize = 3;

/// What to check.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Only the figures of these functions (full names), and these cells (cell ids); all when both are empty.
    pub functions: BTreeSet<String>,
    /// See `functions`.
    pub cells: BTreeSet<String>,
    /// How many figures to look at; `None`: every one.
    pub sample: Option<usize>,
    /// The seed the sample is drawn by.
    pub seed: u64,
    /// No further figures are begun after this time.
    pub time: Option<Duration>,
}

/// One figure whose two answers differ.
#[derive(Clone, Debug)]
pub struct Difference {
    /// The figure, as a call.
    pub cell: String,
    /// The held receipt's hash and when it was issued.
    pub receipt: String,
    /// See `receipt`.
    pub issued: String,
    /// What it would answer today, `None` without a value.
    pub held: Option<String>,
    /// What the recorded cells give, `None` without a value.
    pub anew: Option<String>,
    /// The lowest figure that differs, with its two answers: itself when none below does.
    pub lowest: (String, Option<String>, Option<String>),
}

/// What a check found.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// The instant it began.
    pub asof: String,
    /// The seed of the sample.
    pub seed: u64,
    /// How many held figures there are, of what was asked for.
    pub held: usize,
    /// How many were looked at.
    pub looked_at: usize,
    /// How many gave the same twice.
    pub equal: usize,
    /// Those that did not.
    pub differences: Vec<Difference>,
    /// Those that could not be compared, with why.
    pub not_comparable: Vec<(String, &'static str)>,
}

/// xorshift: the sample is the same for the same seed.
struct Lot(u64);

impl Lot {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }

    fn shuffle<T>(&mut self, all: &mut [T]) {
        for i in (1..all.len()).rev() {
            let j = self.below(i + 1);
            all.swap(i, j);
        }
    }
}

/// What a function's formula, and those it reads, look like.
#[derive(Clone, Copy, Default)]
struct Shape {
    /// It, or one below it, chooses what it reads (`if`, `otherwise`).
    chooses: bool,
    /// The functions between it and recorded cells; many for one that reads itself.
    height: usize,
}

/// The shapes of functions, each worked out once.
struct Shapes<'a> {
    store: &'a (dyn Store + Send + Sync),
    asof: &'a str,
    known: HashMap<String, Shape>,
}

impl Shapes<'_> {
    fn of(&mut self, fn_hash: &str, above: &mut HashSet<String>) -> Shape {
        if let Some(s) = self.known.get(fn_hash) {
            return *s;
        }
        if !above.insert(fn_hash.to_string()) {
            return Shape { chooses: false, height: HIGH };
        }
        let desc: Option<FunctionDescriptor> =
            self.store.descriptor(fn_hash).and_then(|b| crate::unrunnable::descriptor(&b).ok());
        let mut shape = Shape::default();
        if let Some(d) = desc.filter(|d| d.lang != "stored") {
            shape.chooses =
                d.body.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == "if" || w == "otherwise");
            for name in &d.inputs {
                if let Ok(Some(h)) = self.store.resolve_name(name, self.asof) {
                    let below = self.of(&h, above);
                    shape.chooses |= below.chooses;
                    shape.height = shape.height.max(below.height);
                }
            }
            shape.height += 1;
        }
        above.remove(fn_hash);
        self.known.insert(fn_hash.to_string(), shape);
        shape
    }
}

/// Checks the held figures of `store` that `options` asks for; `now` is the instant it begins at. `Err` when it could not be done.
pub fn check(
    engine: &Engine,
    store: &(dyn Store + Send + Sync),
    now: &str,
    options: &Options,
) -> Result<Report, String> {
    let began = Instant::now();
    let failed = |e: datumesh_store::Error| format!("the store: {e}");
    let mut report = Report { asof: now.to_string(), seed: options.seed, ..Report::default() };
    let mut shapes = Shapes { store, asof: now, known: HashMap::new() };
    // The function each name means now.
    let mut means: HashMap<String, Option<String>> = HashMap::new();
    let everything = options.functions.is_empty() && options.cells.is_empty();
    // (how dangerous its shape is, its receipt), and those of definitions no longer in use.
    let mut held: Vec<(u8, String)> = Vec::new();
    let mut older: Vec<String> = Vec::new();
    let mut after: Option<String> = None;
    loop {
        let page = store.held_figures(after.as_deref(), PAGE).map_err(failed)?;
        let last = page.len() < PAGE;
        after = page.last().map(|f| f.cell_id.clone());
        for f in page {
            let name = format!("{}/{}", f.ns, f.fn_name);
            if !(everything || options.functions.contains(&name) || options.cells.contains(&f.cell_id)) {
                continue;
            }
            report.held += 1;
            if !means.contains_key(&name) {
                means.insert(name.clone(), store.resolve_name(&name, now).map_err(failed)?);
            }
            if means[&name].as_deref() != Some(f.fn_hash.as_str()) {
                older.push(f.receipt_hash);
                continue;
            }
            let shape = shapes.of(&f.fn_hash, &mut HashSet::new());
            let danger = u8::from(shape.chooses) * 2 + u8::from(f.kept) * 2 + u8::from(shape.height >= HIGH);
            held.push((danger, f.receipt_hash));
        }
        if last {
            break;
        }
    }
    let mut lot = Lot(options.seed | 1);
    let chosen = draw(held, options.sample, &mut lot);
    // A figure of an older definition answers no question; it takes no place in the sample.
    if options.sample.is_none() {
        for hash in &older {
            if let Some((cell, _)) = cell_of(store, hash) {
                report.not_comparable.push((call(&cell), "older_definition"));
                report.looked_at += 1;
            }
        }
    }
    // With a time to keep, fewer at once: it is looked at between two batches.
    for batch in chosen.chunks(if options.time.is_some() { BATCH / 10 } else { BATCH }) {
        if options.time.is_some_and(|t| began.elapsed() >= t) {
            break;
        }
        let figures: Vec<(Cell, (String, String))> = batch
            .iter()
            .map(|hash| {
                let (cell, issued) = cell_of(store, hash).ok_or_else(|| format!("the store: no receipt {hash}"))?;
                Ok((cell, (hash.clone(), issued)))
            })
            .collect::<Result<_, String>>()?;
        let cells: Vec<Cell> = figures.iter().map(|(c, _)| c.clone()).collect();
        let checked = engine.check_figures(&cells, None).map_err(|e| e.to_string())?;
        for (c, (_, (receipt, issued))) in checked.iter().zip(figures) {
            report.looked_at += 1;
            if let Some(why) = why_not(c) {
                report.not_comparable.push((call(&c.cell), why));
            } else if c.differs() {
                let lowest = c.lowest.as_deref().unwrap_or(c);
                report.differences.push(Difference {
                    cell: call(&c.cell),
                    receipt,
                    issued,
                    held: value(&c.today),
                    anew: value(&c.anew),
                    lowest: (call(&lowest.cell), value(&lowest.today), value(&lowest.anew)),
                });
            } else {
                report.equal += 1;
            }
        }
    }
    Ok(report)
}

/// The sample: the dangerous shapes first, the most dangerous before the others, and a fifth of it (or what they leave) by lot
/// from the rest, so that a fault of a kind not thought of can be found too.
fn draw(mut held: Vec<(u8, String)>, sample: Option<usize>, lot: &mut Lot) -> Vec<String> {
    lot.shuffle(&mut held);
    held.sort_by_key(|(danger, _)| std::cmp::Reverse(*danger));
    let n = sample.unwrap_or(held.len()).min(held.len());
    let plain = held.iter().position(|(danger, _)| *danger == 0).unwrap_or(held.len());
    let by_lot = (held.len() - plain).min((n / 5).max(n.saturating_sub(plain)));
    let mut out: Vec<String> = held[..n - by_lot].iter().map(|(_, h)| h.clone()).collect();
    out.extend(held[plain..plain + by_lot].iter().map(|(_, h)| h.clone()));
    out
}

/// The cell of receipt `hash`, and when it was issued.
fn cell_of(store: &(dyn Store + Send + Sync), hash: &str) -> Option<(Cell, String)> {
    let r = Receipt::from_json(&store.receipt(hash)?).ok()?;
    Some((r.cell().clone(), r.issued().to_string()))
}

fn call(c: &Cell) -> String {
    format_uri(&CellRef { ns: c.ns.clone(), fn_name: c.fn_name.clone(), args: c.args.clone(), asof: None })
}

fn value(o: &Outcome) -> Option<String> {
    match o {
        Outcome::Value(v) => Some(Scalar::lexical(v).to_string()),
        _ => None,
    }
}

/// Why the two answers of a figure are not compared, when they are not.
fn why_not(c: &CheckedFigure) -> Option<&'static str> {
    let refused = |o: &Outcome| match o {
        Outcome::Refused(e) => Some(reason(e)),
        _ => None,
    };
    refused(&c.anew).or_else(|| refused(&c.today)).or(c.own_asof.then_some("own_asof"))
}

fn reason(e: &EngineError) -> &'static str {
    match e {
        EngineError::Unlicensed { .. } | EngineError::NotAccepted { .. } => "permission",
        EngineError::BudgetExceeded { .. } | EngineError::WorkExceeded { .. } | EngineError::DepthExceeded { .. } => {
            "over_the_limit"
        }
        EngineError::BlobUnavailable { .. } | EngineError::InputUnavailable { .. } => "input_not_held",
        EngineError::Invalid(e) if matches!(e.code(), ErrorCode::InputUnavailable | ErrorCode::ForeignUnavailable) => {
            "input_not_held"
        }
        _ => "other",
    }
}

/// What a reason says to a person.
fn said(why: &str) -> &'static str {
    match why {
        "permission" => "no permission for it now",
        "over_the_limit" => "needs more steps in one go than one question may take",
        "own_asof" => "reads its own as-of time",
        "input_not_held" => "reads something that is not held here",
        "older_definition" => "of a definition no longer in use",
        _ => "could not be worked out",
    }
}

fn count(n: usize) -> Value {
    json::parse(n.to_string().as_bytes()).unwrap_or(Value::Null)
}

fn text(s: &str) -> Value {
    Value::String(s.to_string())
}

fn maybe(s: &Option<String>) -> Value {
    s.as_deref().map_or(Value::Null, text)
}

fn object(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

impl Report {
    /// Those not looked at: outside the sample, or past the time.
    pub fn not_looked_at(&self) -> usize {
        self.held.saturating_sub(self.looked_at)
    }

    /// The exit code: 0 when no figure differs, 1 when one does.
    pub fn code(&self) -> i32 {
        i32::from(!self.differences.is_empty())
    }

    /// As one JSON object.
    pub fn to_value(&self) -> Value {
        let differences = self.differences.iter().map(|d| {
            let (cell, held, anew) = &d.lowest;
            object(vec![
                ("anew", maybe(&d.anew)),
                ("cell", text(&d.cell)),
                ("held", maybe(&d.held)),
                ("issued", text(&d.issued)),
                ("lowest", object(vec![("anew", maybe(anew)), ("cell", text(cell)), ("held", maybe(held))])),
                ("receipt", text(&d.receipt)),
            ])
        });
        let others = self.not_comparable.iter().map(|(c, why)| object(vec![("cell", text(c)), ("why", text(why))]));
        object(vec![
            ("asof", text(&self.asof)),
            ("differences", Value::Array(differences.collect())),
            ("equal", count(self.equal)),
            ("held", count(self.held)),
            ("looked_at", count(self.looked_at)),
            ("not_comparable", Value::Array(others.collect())),
            ("not_looked_at", count(self.not_looked_at())),
            // As text: a seed may be longer than a number of JSON is read exactly.
            ("seed", text(&self.seed.to_string())),
        ])
    }

    /// For a person.
    pub fn to_text(&self) -> String {
        let none = |v: &Option<String>| v.clone().unwrap_or_else(|| "no value".to_string());
        let mut out = String::new();
        for d in &self.differences {
            out += &format!("DIFFERENT {}\n  held: {}   worked out anew: {}\n", d.cell, none(&d.held), none(&d.anew));
            out += &format!("  held since {}, receipt {}\n", d.issued, d.receipt);
            let (cell, held, anew) = &d.lowest;
            if *cell != d.cell {
                out += &format!("  begins at {cell}: held {}, anew {}\n", none(held), none(anew));
            }
        }
        out += &format!(
            "{} figures held, {} looked at: {} equal, {} different, {} not compared; {} not looked at (seed {})\n",
            self.held,
            self.looked_at,
            self.equal,
            self.differences.len(),
            self.not_comparable.len(),
            self.not_looked_at(),
            self.seed
        );
        let mut why: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, w) in &self.not_comparable {
            *why.entry(w).or_default() += 1;
        }
        for (w, n) in why {
            out += &format!("  not compared: {n}, {}\n", said(w));
        }
        if !self.differences.is_empty() {
            out += "A different figure is served wrong today. The recorded cells are not touched by this fault.\n";
        }
        out
    }
}

impl Options {
    /// Adds what `words` name: a function by its full name, or a cell by a call or its URI. `Err`: a word that names nothing here.
    pub fn name(&mut self, mesh: &crate::Mesh, now: &str, words: &[String]) -> Result<(), String> {
        for w in words {
            let word = w.strip_prefix("cell://").unwrap_or(w);
            if word.contains(['(', '?']) {
                let t = mesh.resolve(word, false).map_err(|e| format!("{w}: {e:?}"))?;
                self.cells.insert(t.cell_id().to_string());
            } else if mesh.store().resolve_name(word, now).map_err(|e| format!("the store: {e}"))?.is_some() {
                self.functions.insert(word.to_string());
            } else {
                return Err(format!("{w}: no function of that name"));
            }
        }
        Ok(())
    }
}

/// The options in `args` (`[<function or cell>...] [--sample N | --all] [--seed S] [--seconds T] [--json]`), a random seed when
/// none is given; the words that name what to check, and whether JSON is asked for. `Err`: how the call is wrong.
pub fn parse(args: &[String]) -> Result<(Options, Vec<String>, bool), String> {
    let mut options = Options { sample: Some(SAMPLE), ..Options::default() };
    let (mut words, mut json, mut all, mut sample, mut seed) = (Vec::new(), false, false, None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut number = |what: &str| -> Result<u64, String> {
            it.next().and_then(|n| n.parse().ok()).ok_or_else(|| format!("{a}: {what}"))
        };
        match a.as_str() {
            "--all" => all = true,
            "--json" => json = true,
            "--sample" => sample = Some(number("a number of figures")?),
            "--seed" => seed = Some(number("a whole number")?),
            "--seconds" => options.time = Some(Duration::from_secs(number("a number of seconds")?)),
            f if f.starts_with("--") => return Err(format!("unknown flag {f}")),
            w => words.push(w.to_string()),
        }
    }
    match sample {
        Some(_) if all => return Err("--sample or --all, not both".into()),
        Some(0) => return Err("--sample: at least 1".into()),
        Some(n) => options.sample = Some(usize::try_from(n).unwrap_or(usize::MAX)),
        None if all => options.sample = None,
        None => {}
    }
    options.seed = match seed {
        Some(s) => s,
        None => {
            let mut b = [0u8; 4];
            getrandom::fill(&mut b).map_err(|e| format!("random: {e}"))?;
            u64::from(u32::from_le_bytes(b))
        }
    };
    Ok((options, words, json))
}
