//! `POST /whatif` (spec-0.6.0, 5.9; Build 2 Part 3, E1 and E2) and the cycle answer (E3).
//!
//! A scenario is the value a cell would have under overrides: it is labelled a scenario, carries no
//! receipt, no trust and no signature, and is never stored or served at `/cell`. The body is the
//! JSON of 5.9: `cell`, optional `asof`, `overrides` (value overrides `{cell, value}` and slice
//! overrides `{slice, add, remove}`), and optional `solve` (`vary`, `target`, `equals`, `lo`, `hi`).
//! `"checks": true` asks for what the checks on each figure's way say, with the overrides in place (16.10, provisional):
//! `checks`, beside the scenario in its envelope; another value is `E_SCHEMA`. Another mesh knows nothing of the overrides, so
//! a function of its own that has a check counts as one `not_checked`.
//! Any other member is `E_SCHEMA`; so is a missing `cell` or `overrides`, and empty overrides
//! without `solve`.
//!
//! `cells`, a list of cells, in place of `cell` (provisional) asks the scenario of each under the same overrides and as of
//! one instant: 200 with a list, one `{"envelope", "request", "status"}` for each in the order asked, as a batch's items
//! (5.7) with the request as it was given. One's error is its own; an error of the body or of an override refuses them all.
//!
//! The scenario is the value the books would give if the change were recorded: a changed cell is seen so by every read it
//! belongs to, and overrides that contradict each other are refused. The cells given a value that are not recorded are said
//! beside the envelope, whose members 5.9 fixes (provisional): with `cells` in each item as `not_recorded`, at most ten canonical
//! calls, and `not_recorded_total` when there are more; with `cell` as their number, in a header.
use datumesh_core::json::{self, Value};
use datumesh_core::{Answer, Cell, CellRef, Checks, CycleFix, ErrorCode, Fault, Scalar, Scenario, Type};
use datumesh_engine::{EngineError, Figure, Overrides, ScenarioAnswer, ScenarioOverride, Solve};

use crate::apikeys::Principal;
use crate::call::{self, Target};
use crate::envelope::{self, Cache, Reply};
use crate::mesh::Inner;

/// The most cells one request may ask under one set of overrides (provisional).
pub(crate) const MAX_CELLS: usize = 64;

/// The most cells `not_recorded` names.
const MOST_NAMED: usize = 10;

/// How many cells the body asks: what a mesh charges for it.
pub(crate) fn asked(body: &[u8]) -> usize {
    match json::parse(body).ok().as_ref().and_then(|v| v.get("cells")) {
        Some(Value::Array(a)) => a.len().clamp(1, MAX_CELLS),
        _ => 1,
    }
}

/// A `bad_request` reply with `code`.
fn bad(code: ErrorCode) -> Reply {
    envelope::bad_request_reply(code)
}

/// The member `k` of `v` as a string, or `None` when it is absent; `Err` when it is not a string.
fn opt_text<'a>(v: &'a Value, k: &str) -> Result<Option<&'a str>, ErrorCode> {
    match v.get(k) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(ErrorCode::Schema),
    }
}

/// The typed scalar `{"type", "value"}` of an override, as the canonical checks read it.
fn typed(v: &Value) -> Result<Scalar, ErrorCode> {
    let (Some(ty), Some(value)) = (v.get("type").and_then(Value::as_str), v.get("value").and_then(Value::as_str))
    else {
        return Err(ErrorCode::Schema);
    };
    let ty = Type::from_name(ty).ok_or(ErrorCode::CanonType)?;
    Scalar::from_lexical(ty, value).map_err(|e| e.code())
}

/// A number of a solve: a lexical number.
fn number(text: &str) -> Result<Scalar, ErrorCode> {
    Scalar::from_lexical(Type::Number, text).map_err(|e| e.code())
}

/// The keys of an object, or `E_SCHEMA` unless they are exactly `want`.
fn exactly(v: &Value, want: &[&str]) -> Result<(), ErrorCode> {
    let Value::Object(m) = v else { return Err(ErrorCode::Schema) };
    if m.len() != want.len() || !want.iter().all(|k| m.iter().any(|(x, _)| x == k)) {
        return Err(ErrorCode::Schema);
    }
    Ok(())
}

/// A cell's JSON as a canonical override names it.
fn cell_value(c: &Cell) -> Value {
    c.to_value()
}

/// The members of an item of `cells` that name the cells given a value and not recorded, each with a comma before it;
/// nothing when there is none.
fn not_recorded_members(cells: &[Cell]) -> Vec<u8> {
    if cells.is_empty() {
        return Vec::new();
    }
    let call = |c: &Cell| Value::String(call::canonical_call(&c.function_name(), &c.args));
    let mut out = b",\"not_recorded\":".to_vec();
    out.extend_from_slice(&Value::Array(cells.iter().take(MOST_NAMED).map(call).collect()).to_jcs());
    if cells.len() > MOST_NAMED {
        out.extend_from_slice(format!(",\"not_recorded_total\":{}", cells.len()).as_bytes());
    }
    out
}

/// An override of a scenario as the answer's `overrides` array lists it (5.9).
fn override_value(o: &ScenarioOverride) -> Value {
    match o {
        ScenarioOverride::Value { cell, value } => {
            Value::Object(vec![("cell".into(), cell_value(cell)), ("value".into(), value.to_value())])
        }
        ScenarioOverride::Members { slice, members } => {
            // The echo (5.9): the members sorted by cell id, present even when empty, no `add` or `remove`.
            let mut sorted: Vec<&(Cell, Scalar)> = members.iter().collect();
            sorted.sort_by_key(|(c, _)| c.id());
            Value::Object(vec![
                ("slice".into(), cell_value(slice)),
                (
                    "members".into(),
                    Value::Array(
                        sorted
                            .into_iter()
                            .map(|(c, v)| {
                                Value::Object(vec![("cell".into(), cell_value(c)), ("value".into(), v.to_value())])
                            })
                            .collect(),
                    ),
                ),
            ])
        }
        ScenarioOverride::Slice { slice, add, remove } => Value::Object(vec![
            ("slice".into(), cell_value(slice)),
            (
                "add".into(),
                Value::Array(
                    add.iter()
                        .map(|(c, v)| {
                            Value::Object(vec![("cell".into(), cell_value(c)), ("value".into(), v.to_value())])
                        })
                        .collect(),
                ),
            ),
            ("remove".into(), Value::Array(remove.iter().map(cell_value).collect())),
        ]),
        _ => Value::Null,
    }
}

impl Inner {
    /// Resolves a request's cell text (a call or a URI rest) as of `at`, a slice when `slice`.
    fn whatif_cell(
        &self,
        text: &str,
        at: &str,
        principal: Option<&Principal>,
        slice: bool,
    ) -> Result<std::sync::Arc<Target>, Reply> {
        let t = call::resolve(text, at, &self.config.aliases, self, slice).map_err(|r| match r {
            // A string that is neither a call nor a cell URI's rest: a URI that does not parse.
            call::Rejection::BadRequest(ErrorCode::CanonName) => bad(ErrorCode::ParseUri),
            other => self.rejection_to(other, None, principal),
        })?;
        let (refused, _) = self.policy(&t, principal);
        match refused {
            Some(r) => Err(r),
            None => Ok(t),
        }
    }

    /// A cell of the body, as a call or a cell URI's rest (a string), or as a cell object of 4.4
    /// (`{ns, fn, fn_hash, args}`, `*` for an open argument of a slice).
    fn cell_ref_of(&self, v: &Value, at: &str, principal: Option<&Principal>, slice: bool) -> Result<CellRef, Reply> {
        match v {
            Value::String(text) => self.whatif_cell(text, at, principal, slice).map(|t| t.reference.clone()),
            Value::Object(_) => {
                let c = Cell::from_value(v).map_err(|e| bad(e.code()))?;
                Ok(CellRef { ns: c.ns, fn_name: c.fn_name, args: c.args, asof: None })
            }
            _ => Err(bad(ErrorCode::Schema)),
        }
    }

    /// `POST /whatif`: the scenario of the body's cell, or of each of its cells, under its overrides (5.9).
    /// `not_recorded`: how many cells the scenario of `cell` gives a value that are not recorded.
    pub(crate) fn whatif(&self, body: &[u8], principal: Option<&Principal>, not_recorded: &mut usize) -> Reply {
        let current = json::parse(body).is_ok_and(|v| v.get("asof").is_none());
        self.whole(&self.now(), current, |now, _| {
            *not_recorded = 0;
            self.whatif_as_of(body, now, principal, not_recorded)
        })
    }

    /// Before the scenario of `target` as of `at`, for a question that names no asof (`current`): the other meshes' cells below
    /// its held figure are looked at again when their time has passed, as `/cell` does; or the refusal.
    fn looked_again(
        &self,
        target: &Target,
        at: &str,
        current: bool,
        principal: Option<&Principal>,
    ) -> Result<(), Reply> {
        if !current || !self.foreign.any_cells() {
            return Ok(());
        }
        let stored = target.bound.descriptor.lang == "stored";
        let looked = self.foreign.prepare(&target.cell, stored, None).and_then(|()| {
            match self.store.computed_asof(target.cell_id(), at) {
                Ok(Some(v)) => self.foreign.refresh_deps_counted(&v.receipt_hash, at, false, Some(&self.metrics)),
                _ => Ok(false),
            }
        });
        for id in self.foreign.take_invalidated() {
            self.version_added(&id);
        }
        looked.map(|_| ()).map_err(|e| self.foreign_reply(&e, principal))
    }

    /// [`Inner::whatif`], as of `now` when the body names no asof.
    fn whatif_as_of(&self, body: &[u8], now: &str, principal: Option<&Principal>, not_recorded: &mut usize) -> Reply {
        let v = match json::parse(body) {
            Ok(v) => v,
            Err(e) => return bad(e.code()),
        };
        let Value::Object(members) = &v else { return bad(ErrorCode::Schema) };
        for (k, _) in members {
            if !matches!(k.as_str(), "cell" | "cells" | "asof" | "overrides" | "solve" | "checks") {
                return bad(ErrorCode::Schema);
            }
        }
        let checks = match v.get("checks") {
            None => false,
            Some(Value::Bool(true)) => true,
            Some(_) => return bad(ErrorCode::Schema),
        };
        let many = match v.get("cells") {
            None => None,
            // One or the other; a solve is of one cell.
            Some(_) if v.get("cell").is_some() || v.get("solve").is_some() => return bad(ErrorCode::Schema),
            // At least one cell (5.9).
            Some(Value::Array(a)) if a.is_empty() => return bad(ErrorCode::Schema),
            Some(Value::Array(a)) if a.len() > MAX_CELLS => return bad(ErrorCode::CanonLimit),
            Some(Value::Array(a)) => match a.iter().map(Value::as_str).collect::<Option<Vec<&str>>>() {
                Some(texts) => Some(texts),
                None => return bad(ErrorCode::Schema),
            },
            Some(_) => return bad(ErrorCode::Schema),
        };
        let (asof, Some(cell_text), Some(overrides), solve) = (
            opt_text(&v, "asof"),
            if many.is_some() { Some("") } else { v.get("cell").and_then(Value::as_str) },
            v.get("overrides").and_then(|o| match o {
                Value::Array(a) => Some(a),
                _ => None,
            }),
            v.get("solve"),
        ) else {
            return bad(ErrorCode::Schema);
        };
        let asof = match asof {
            Ok(a) => a.map(|a| crate::instant::canonical_or_same(a, true)),
            Err(c) => return bad(c),
        };
        if overrides.is_empty() && solve.is_none() {
            return bad(ErrorCode::Schema);
        }
        if let Some(a) = &asof {
            if let Err(e) = datumesh_core::lexical::check_instant(a, "$") {
                return bad(e.code());
            }
        }
        let current = asof.is_none();
        let at = asof.unwrap_or_else(|| now.to_string());
        if let Some(texts) = many {
            return match self.overrides_of(overrides, &at, principal) {
                Ok(ov) => self.whatif_many(&texts, &at, current, &ov, checks, principal),
                Err(r) => r,
            };
        }
        let target = match self.whatif_cell(cell_text, &at, principal, false) {
            Ok(t) => t,
            Err(r) => return r,
        };
        let ov = match self.overrides_of(overrides, &at, principal) {
            Ok(ov) => ov,
            Err(r) => return r,
        };
        let solve = match solve {
            None => None,
            Some(s) => {
                if let Err(c) = exactly(s, &["vary", "target", "equals", "lo", "hi"]) {
                    return bad(c);
                }
                let text = |k: &str| s.get(k).and_then(Value::as_str).ok_or(ErrorCode::Schema);
                let vary = match self.cell_ref_of(s.get("vary").unwrap_or(&Value::Null), &at, principal, false) {
                    Ok(c) => c,
                    Err(reply) => return reply,
                };
                let target_ref = match self.cell_ref_of(s.get("target").unwrap_or(&Value::Null), &at, principal, false)
                {
                    Ok(c) => c,
                    Err(reply) => return reply,
                };
                let num = |k: &str| text(k).and_then(|t| number(t).map_err(|_| ErrorCode::CanonNumber));
                let (equals, lo, hi) = match (num("equals"), num("lo"), num("hi")) {
                    (Ok(e), Ok(l), Ok(h)) => (e, l, h),
                    (Err(c), _, _) | (_, Err(c), _) | (_, _, Err(c)) => return bad(c),
                };
                Some(Solve::new(vary, target_ref, equals, lo, hi))
            }
        };
        if let Err(r) = self.looked_again(&target, &at, current && target.asof().is_none(), principal) {
            return r;
        }
        // An asof of the cell's own reference stands before the body's now.
        let named = !current || target.reference.asof.is_some();
        let at = target.reference.asof.as_deref().filter(|_| current).unwrap_or(&at);
        // As of now, pinned at the arrival, the engine may keep the lists it reads; as of a named instant it keeps none.
        let answer = match named {
            true => self.engine.whatif(&target.reference, Some(at), &ov, solve.as_ref()),
            false => self.engine.whatif_current(&target.reference, at, &ov, solve.as_ref()),
        };
        self.foreign.look_ahead(|ahead| {
            drop(self.engine.whatif(&target.reference, Some(ahead), &ov, solve.as_ref()));
        });
        match answer {
            Ok(a) => {
                *not_recorded = self.not_recorded(&a.not_recorded, &a.asof, principal).len();
                let checks = checks.then(|| self.scenario_checks(&a, principal));
                self.scenario_reply(a, checks)
            }
            Err(e) => self.whatif_error(e, principal),
        }
    }

    /// The overrides of a body (5.9), its cells resolved as of `at`; or the refusal of the first that is not one.
    fn overrides_of(&self, items: &[Value], at: &str, principal: Option<&Principal>) -> Result<Overrides, Reply> {
        let mut ov = Overrides::new();
        for item in items {
            let Value::Object(_) = item else { return Err(bad(ErrorCode::Schema)) };
            if item.get("slice").is_some() {
                // R3: `members` replaces the slice's whole member set and excludes `add` and `remove` (5.9).
                if item.get("members").is_some() {
                    if item.get("add").is_some() || item.get("remove").is_some() {
                        return Err(bad(ErrorCode::SliceMember));
                    }
                    exactly(item, &["slice", "members"]).map_err(bad)?;
                    let slice = self.cell_ref_of(item.get("slice").unwrap_or(&Value::Null), at, principal, true)?;
                    let Some(Value::Array(given)) = item.get("members") else { return Err(bad(ErrorCode::Schema)) };
                    let mut members = Vec::new();
                    for m in given {
                        exactly(m, &["cell", "value"]).map_err(bad)?;
                        let cell = self.cell_ref_of(m.get("cell").unwrap_or(&Value::Null), at, principal, false)?;
                        let value = typed(m.get("value").unwrap_or(&Value::Null)).map_err(bad)?;
                        members.push((cell, value));
                    }
                    ov = ov.slice_members(slice, members);
                    continue;
                }
                exactly(item, &["slice", "add", "remove"]).map_err(bad)?;
                let slice = self.cell_ref_of(item.get("slice").unwrap_or(&Value::Null), at, principal, true)?;
                let add_items = match item.get("add") {
                    Some(Value::Array(a)) => a,
                    _ => return Err(bad(ErrorCode::Schema)),
                };
                let mut add = Vec::new();
                for a in add_items {
                    exactly(a, &["cell", "value"]).map_err(bad)?;
                    let cell = self.cell_ref_of(a.get("cell").unwrap_or(&Value::Null), at, principal, false)?;
                    let value = typed(a.get("value").unwrap_or(&Value::Null)).map_err(bad)?;
                    add.push((cell, value));
                }
                let remove_items = match item.get("remove") {
                    Some(Value::Array(r)) => r,
                    _ => return Err(bad(ErrorCode::Schema)),
                };
                let mut remove: Vec<CellRef> = Vec::new();
                for r in remove_items {
                    remove.push(self.cell_ref_of(r, at, principal, false)?);
                }
                ov = ov.slice(slice, add, remove);
            } else {
                exactly(item, &["cell", "value"]).map_err(bad)?;
                let cell = self.cell_ref_of(item.get("cell").unwrap_or(&Value::Null), at, principal, false)?;
                let value = typed(item.get("value").unwrap_or(&Value::Null)).map_err(bad)?;
                ov = ov.value(cell, value);
            }
        }
        Ok(ov)
    }

    /// The scenario of each of `texts` under `ov` as of `at`: a list of `{"envelope", "request", "status"}` in order, each with
    /// `not_recorded` when there is any, and its checks when `checks`.
    fn whatif_many(
        &self,
        texts: &[&str],
        at: &str,
        current: bool,
        ov: &Overrides,
        checks: bool,
        principal: Option<&Principal>,
    ) -> Reply {
        let mut replies: Vec<Option<Reply>> = Vec::with_capacity(texts.len());
        let mut not_recorded: Vec<Vec<u8>> = vec![Vec::new(); texts.len()];
        let (mut asked, mut places) = (Vec::new(), Vec::new());
        for (i, text) in texts.iter().enumerate() {
            replies.push(match self.whatif_cell(text, at, principal, false) {
                // The asof is the body's: one for all.
                Ok(t) if t.reference.asof.is_some() => Some(bad(ErrorCode::Schema)),
                Ok(t) => match self.looked_again(&t, at, current, principal) {
                    Ok(()) => {
                        asked.push(t.reference.clone());
                        places.push(i);
                        None
                    }
                    Err(r) => Some(r),
                },
                Err(r) => Some(r),
            });
        }
        let answers = match current {
            true => self.engine.whatif_many_current(&asked, at, ov),
            false => self.engine.whatif_many(&asked, Some(at), ov),
        };
        self.foreign.look_ahead(|ahead| drop(self.engine.whatif_many(&asked, Some(ahead), ov)));
        let answers = match answers {
            Ok(a) => a,
            Err(e) => return self.whatif_error(e, principal),
        };
        // One set of overrides, so the same cells for every item.
        let new = answers
            .iter()
            .flatten()
            .next()
            .map(|a| not_recorded_members(&self.not_recorded(&a.not_recorded, &a.asof, principal)));
        for (i, answer) in places.into_iter().zip(answers) {
            replies[i] = Some(match answer {
                Ok(a) => {
                    not_recorded[i] = new.clone().unwrap_or_default();
                    let checks = checks.then(|| self.scenario_checks(&a, principal));
                    self.scenario_reply(a, checks)
                }
                Err(e) => self.whatif_error(e, principal),
            });
        }
        let mut out = b"[".to_vec();
        for ((text, reply), new) in texts.iter().zip(&replies).zip(&not_recorded) {
            let Some(reply) = reply else { return envelope::error_reply(ErrorCode::EvalUnavailable) };
            if out.len() > 1 {
                out.push(b',');
            }
            out.extend_from_slice(b"{\"envelope\":");
            out.extend_from_slice(&reply.body);
            // Beside a scenario only.
            if reply.status == 200 {
                out.extend_from_slice(new);
            }
            out.extend_from_slice(b",\"request\":");
            out.extend_from_slice(&Value::String(text.to_string()).to_jcs());
            out.extend_from_slice(format!(",\"status\":{}}}", reply.status).as_bytes());
        }
        out.push(b']');
        Reply::json(200, out, Cache::NoStore)
    }

    /// Of the cells `given` a value in a scenario as of `asof` that this store has none for, those that are not recorded: one of
    /// another mesh may be recorded there and not yet held here, so that mesh is asked, and one it does not tell is left out.
    /// So is one of a function that `principal` may not read, as its checks are (16.10).
    fn not_recorded(&self, given: &[Cell], asof: &str, principal: Option<&Principal>) -> Vec<Cell> {
        let told = |c: &&Cell| !self.refuses(&c.function_name(), principal);
        let new = |c: &&Cell| {
            !self.foreign.is_foreign(&c.function_name())
                || (self.foreign.prepare(c, true, Some(asof)).is_ok()
                    && matches!(self.store.stored_asof(&c.id(), asof), Ok(v) if v.as_ref().is_none_or(|v| v.withdrawn)))
        };
        given.iter().filter(told).filter(new).cloned().collect()
    }

    /// What the checks on the way of a scenario's figure say, with its overrides in place (16.10).
    fn scenario_checks(&self, a: &ScenarioAnswer, principal: Option<&Principal>) -> Checks {
        self.checks_of(Figure::Scenario(a), &a.asof, false, principal)
    }

    /// The scenario answer (5.9), with its checks when they were asked: the envelope the core's builder makes, checked by
    /// its rules.
    fn scenario_reply(&self, a: ScenarioAnswer, checks: Option<Checks>) -> Reply {
        let overrides = Value::Array(a.overrides.iter().map(override_value).collect());
        let built = Scenario::new(a.cell, a.value, &a.asof, &overrides).and_then(|s| match a.solved {
            Some((vary, value)) => s.with_solved(vary, value),
            None => Ok(s),
        });
        let built = built.map(Answer::scenario).and_then(|a| match checks {
            Some(c) => a.with_checks(c),
            None => Ok(a),
        });
        match built {
            Ok(a) => envelope::answer_reply(&a, Cache::NoStore),
            Err(_) => envelope::error_reply(ErrorCode::EvalUnavailable),
        }
    }

    /// The reply of an engine error of `whatif`: a `not_covered` with its fault or its stop (as
    /// `principal` may have it), a `bad_request` with its code, an `error` (a cycle with its path and fixes).
    fn whatif_error(&self, e: EngineError, principal: Option<&Principal>) -> Reply {
        match e {
            EngineError::NotCovered { fault } => {
                let a = match fault {
                    Some(f) => Answer::not_covered().with_fault(f),
                    None => Answer::not_covered(),
                };
                envelope::answer_reply(&a, Cache::NoStore)
            }
            EngineError::Stopped(s) => match crate::mesh::said_of(&s) {
                Some(said) => envelope::answer_reply(&Answer::stopped(self.told_to(said, principal).0), Cache::NoStore),
                None => envelope::error_answer_reply(ErrorCode::EvalUnavailable, None),
            },
            EngineError::WhatifNoSolution => {
                envelope::answer_reply(&Answer::not_covered().with_fault(Fault::WhatifNoSolution), Cache::NoStore)
            }
            EngineError::Override(code) => match ErrorCode::from_code(&code) {
                Some(c) => bad(c),
                None => bad(ErrorCode::Schema),
            },
            EngineError::Cycle { path } => self.cycle_reply(&path, None, None),
            other => {
                if let Some(e) = crate::mesh::foreign_failure(&other) {
                    return self.foreign_reply(&e, principal);
                }
                let (request, code) = crate::mesh::engine_code(&other);
                if request {
                    bad(code)
                } else {
                    envelope::error_answer_reply(code, None)
                }
            }
        }
    }

    /// The `error` answer of a cycle (5.5, 15.12; Build 2 Part 3, E3): the path of calls in read
    /// order, and the fixes that apply: `asof` and `solver` always, `lag` when the cycle passes
    /// through a function with a `date` or `instant` argument, `step` through one with a `number`
    /// argument. `at` is the request's asof (the mesh's now when it has none).
    pub(crate) fn cycle_reply(&self, path: &[String], at: Option<&str>, fn_hash: Option<&str>) -> Reply {
        let at = at.map_or_else(|| self.now(), str::to_string);
        let (mut lag, mut step) = (false, false);
        for call in path {
            let name = call.split('(').next().unwrap_or("");
            let Ok(Some(b)) = self.store.resolve_binding(name, &at).map(|b| b.map(|b| b.fn_hash)) else { continue };
            let Ok(d) = self.descriptor(&b) else { continue };
            for decl in d.signature.args.values() {
                match decl.ty {
                    Type::Date | Type::Instant => lag = true,
                    Type::Number => step = true,
                    _ => {}
                }
            }
        }
        let mut fixes = vec![CycleFix::Asof];
        if lag {
            fixes.push(CycleFix::Lag);
        }
        if step {
            fixes.push(CycleFix::Step);
        }
        fixes.push(CycleFix::Solver);
        match datumesh_core::Cycle::new(path.to_vec(), fixes) {
            Ok(cycle) => match Answer::error(ErrorCode::EvalUnavailable).and_then(|a| a.with_cycle(cycle)) {
                Ok(a) => {
                    let a = envelope::with_fn_hash(a, fn_hash)
                        .with_status(envelope::error_status(ErrorCode::EvalUnavailable));
                    envelope::answer_reply(&a, Cache::NoStore)
                }
                Err(_) => envelope::error_reply(ErrorCode::EvalUnavailable),
            },
            Err(_) => envelope::error_reply(ErrorCode::EvalUnavailable),
        }
    }
}
