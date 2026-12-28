//! A slice of a computed method (a formula, or any function whose `lang` is not `stored`): the ids its definition lists
//! (`extent`, SPEC 15.13 "Extents"), or for the keys of a class that lists its objects (`extent.objects_from`, 16.1) the objects
//! it has as of the instant ([`crate::objects`]), in key order, each answered as its own question, as `/cell` answers it:
//! its own fuel, its own receipt, its own trust (5.6; the page claims nothing about a total).
//!
//! **A member without a value does not appear, and the answer says so.** `left_out` is `{"count", "reasons"}` (a name of
//! ours, provisional): how many ids gave no member, and how many for each fault, error code or outcome. It counts **this
//! page**: the ids after the page before it and up to where this page's `next` goes on (to the end of the list when there
//! is no `next`), so the counts of a walk add up to the whole list's. It is absent when none was left out. (datumesh-local's
//! `get` evaluates the whole list for its summary, and its `left_out` counts the whole list.) CSV carries it as the headers
//! `x-datumesh-left-out` (the count) and `x-datumesh-left-out-reasons`, Arrow as the schema metadata `left_out` and
//! `left_out_reasons`. With the reason `E_FORMULA_STOP` it has `stops` too (15.12, provisional): the texts of the ids that
//! stopped, and how many gave each; in CSV `x-datumesh-left-out-stops`, in Arrow `left_out_stops`, both as JSON (the header in
//! ASCII, other characters as `\uXXXX`).
//!
//! **What a page costs.** Over an `extent`: nothing is read for the ids. Over a class's objects: the class as bound at the
//! instant (its binding, its descriptor and its parents'), then for each method the class lists, one page of the store's
//! index, of as many rows as the page asks for (50 to 1,000), and another when the walk goes past it; where another
//! argument's ids stand between two class keys, that for each of them. What is held is those pages, never the list. Either way each id is answered as one `/cell`
//! read is, so the work of a page grows with the ids it walks, never with the class: at most the page's members, the ids
//! with no value among them, and the one after. The list is read as of the slice's instant, which `next` carries, so a
//! walk is of one list however long it takes.
//!
//! **What a page costs at most.** Each id has the fuel of a request of its own (the engine's), so one id's work is never
//! charged to another; the page's own bound is time. After the budget ([`crate::Config::budget`]) the page takes no further
//! member; it only looks whether one follows, for at most [`LOOK_AHEAD`] ids and [`GRACE`], and an id begun is finished: the
//! budget, the grace and one question. The page then ends with the members done and a `next`; the ids not reached are the
//! next page's, never `left_out`, which is for an id that fails as a request of its own. A
//! CSV or Arrow answer with more members after it says so: the `Link` to the next page when a `limit` was named or the
//! budget cut it, and always `x-datumesh-truncated: true` (Arrow: the metadata `truncated`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use datumesh_core::json::{self, Value};
use datumesh_core::{Answer, Arg, Args, ErrorCode, LeftOut, Receipt, Scalar, Slice, SlicePage};
use datumesh_formula::eval::{cmp_scalar, extent_cells, PatternArg, SliceKey};

use crate::apikeys::Principal;
use crate::call::Target;
use crate::envelope::{self, Bytes, Cache, Reply};
use crate::mesh::{Inner, ReceiptInfo};
use crate::objects::ObjectCells;
use crate::slice::{self, Form, Row, SliceQuery, SliceReply};

/// The most cells a slice of a computed method enumerates (15.13).
const MAX_CELLS: u64 = 1_048_576;
/// The ids tried after the budget has passed, to find whether a member follows, before the page ends where it is.
const LOOK_AHEAD: usize = 256;
/// The time those ids may take together, after the budget.
const GRACE: Duration = Duration::from_secs(1);

/// The ids that gave no member, by reason, and the texts of those that stopped: core's [`LeftOut`] once there is one.
#[derive(Default)]
struct Reasons {
    reasons: BTreeMap<String, u64>,
    stops: BTreeMap<String, u64>,
}

/// Adds what `from` counted to `to`, and empties it.
fn move_reasons(to: &mut Reasons, from: &mut Reasons) {
    let from = std::mem::take(from);
    for (k, n) in from.reasons {
        *to.reasons.entry(k).or_default() += n;
    }
    for (k, n) in from.stops {
        *to.stops.entry(k).or_default() += n;
    }
}

/// `left_out` in the CSV and Arrow forms: the reasons (or the stops) as JSON, and as a header's text.
fn counts_json(of: &BTreeMap<String, u64>) -> String {
    let v = Value::Object(of.iter().map(|(k, n)| (k.clone(), envelope::num(*n))).collect());
    String::from_utf8(v.to_jcs()).unwrap_or_default()
}

/// JSON text as a header may carry it: what is not visible ASCII as `\uXXXX`.
fn ascii_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if (' '..='~').contains(&c) {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

fn reasons_text(o: &LeftOut) -> String {
    o.reasons.iter().map(|(k, n)| format!("{k}={n}")).collect::<Vec<_>>().join(", ")
}

/// Why a slice's cells cannot be listed.
pub(crate) enum NoList {
    /// The open argument with no `extent`.
    NoIds(String),
    /// More than [`MAX_CELLS`] cells.
    TooMany,
    /// The descriptor's extent does not read.
    Broken,
    /// The store failed.
    Failed(ErrorCode),
}

/// The cells of a page's walk, in key order.
enum Ids<'a> {
    /// Those of an extent, from an index on.
    Extent(Cells, u64),
    /// Those at a class's objects.
    Objects(Box<ObjectCells<'a>>),
}

impl Ids<'_> {
    /// The next cell's arguments.
    fn next(&mut self) -> Result<Option<Args>, ErrorCode> {
        match self {
            Ids::Extent(cells, at) => {
                let i = *at;
                *at += 1;
                Ok((i < cells.total).then(|| cells.args(i)))
            }
            Ids::Objects(cells) => cells.next(),
        }
    }
}

/// The ids the definition of a slice's function lists (its `extent`s).
pub(crate) struct Listed {
    name: String,
    function: datumesh_formula::Function,
}

impl Listed {
    fn of(target: &Target) -> Result<Listed, NoList> {
        let descriptor = target.bound.descriptor.to_value();
        let function = datumesh_formula::Function::from_value(&descriptor).map_err(|_| NoList::Broken)?;
        Ok(Listed { name: target.fn_name(), function })
    }

    /// The ids of the argument `arg`, ascending.
    pub(crate) fn ids(&self, arg: &str) -> Result<Vec<Scalar>, NoList> {
        if self.function.signature.args.get(arg).is_none_or(|d| d.extent.is_none()) {
            return Err(NoList::NoIds(arg.to_string()));
        }
        let one =
            SliceKey { name: self.name.clone(), args: [(arg.to_string(), PatternArg::Open)].into_iter().collect() };
        let cells = extent_cells(&self.function, &one).map_err(|c| match c {
            datumesh_formula::Code::Unbounded => NoList::TooMany,
            _ => NoList::Broken,
        })?;
        Ok(cells.into_iter().filter_map(|mut c| c.remove(arg)).collect())
    }
}

/// The cells of a computed method's slice, by index in key order (15.13: the arguments in ascending name order, the last
/// moving fastest), without holding them all.
struct Cells {
    lists: Vec<(String, Vec<Scalar>)>,
    total: u64,
}

impl Cells {
    fn of(target: &Target, listed: &Listed) -> Result<Cells, NoList> {
        let mut lists = Vec::with_capacity(target.cell.args.len());
        let mut total: u64 = 1;
        for (name, a) in &target.cell.args {
            let values = match a {
                Arg::Value(v) => vec![v.clone()],
                Arg::Slice => listed.ids(name)?,
            };
            total = total.saturating_mul(values.len() as u64);
            lists.push((name.clone(), values));
        }
        if total > MAX_CELLS {
            return Err(NoList::TooMany);
        }
        Ok(Cells { lists, total })
    }

    /// The arguments of the cell at `i`.
    fn args(&self, mut i: u64) -> Args {
        let mut out = Args::new();
        for (name, values) in self.lists.iter().rev() {
            let n = values.len() as u64;
            out.insert(name.clone(), Arg::Value(values[(i % n) as usize].clone()));
            i /= n;
        }
        out
    }

    /// The index of the first cell after `key` (the open arguments' values, in name order), which need not be a cell of
    /// the list. `None` when the key has not the open arguments' types.
    fn after(&self, key: &[Scalar], open: &[String]) -> Option<u64> {
        let mut at: u64 = 0;
        let mut exact = true;
        for (name, values) in &self.lists {
            at *= values.len() as u64;
            let Some(k) = open.iter().position(|o| o == name) else { continue };
            let v = key.get(k)?;
            if values.first().is_some_and(|x| x.ty() != v.ty()) {
                return None;
            }
            if exact {
                let p = values.partition_point(|x| cmp_scalar(x, v) == std::cmp::Ordering::Less);
                exact = values.get(p).is_some_and(|x| cmp_scalar(x, v) == std::cmp::Ordering::Equal);
                at += p as u64;
            }
        }
        Some(if exact { at + 1 } else { at })
    }
}

/// A member of a page: its envelope and its receipt.
struct Member {
    info: Arc<ReceiptInfo>,
    answer: Answer,
}

impl Member {
    fn row(&self) -> Row<'_> {
        let r = &self.info.parsed;
        Row { args: &r.cell().args, value: r.value(), receipt: r.hash(), tx: r.tx(), asof: r.asof() }
    }
}

/// A page's walk over the ids.
#[derive(Default)]
struct Walk {
    members: Vec<Member>,
    left_out: Reasons,
    /// The key a following page goes on after, when there is one.
    next: Option<Vec<Scalar>>,
    /// The budget ended the page, not its size.
    cut: bool,
    /// An id failed for a reason that may pass (a store or a mesh not reached): the answer is not to be kept.
    passing: bool,
}

/// The envelope of one member's answer read back: the member, or why there is none.
enum One {
    Member(Box<Member>),
    /// The reason, the text when it stopped, and whether it may pass.
    None(String, Option<String>, bool),
}

impl Inner {
    /// One id of the slice, answered as `/cell` answers it, with its checks when `target` asks for them (16.10).
    fn slice_member(&self, target: &Target, now: &str, principal: Option<&Principal>) -> One {
        let reply = self.answer_target(target, now, None, false, false);
        let Ok(v) = json::parse(&reply.body) else { return One::None("E_EVAL_UNAVAILABLE".into(), None, true) };
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let outcome = text("outcome").unwrap_or_default();
        if matches!(outcome.as_str(), "ok" | "stale") {
            let info = v
                .get("receipt")
                .and_then(|r| Receipt::from_json(&r.to_jcs()).ok())
                .and_then(|r| self.receipt_info(&crate::publish::receipt_json(&r)));
            let Some(info) = info else { return One::None("E_EVAL_UNAVAILABLE".into(), None, true) };
            let answer = if outcome == "stale" {
                let age = v.get("age_seconds").and_then(Value::as_number_text).and_then(|t| t.parse().ok());
                Answer::stale(info.parsed.clone(), info.trust, age.unwrap_or(0))
            } else {
                Answer::ok(info.parsed.clone(), info.trust)
            };
            let answer = envelope::with_fn_hash(answer, Some(&info.parsed.cell().fn_hash));
            let checks = target.checks.then(|| self.checks_beside(&reply, target, now, principal)).flatten();
            let answer = match checks.map(|c| answer.clone().with_checks(c)).transpose() {
                Ok(with) => with.unwrap_or(answer),
                Err(_) => return One::None("E_EVAL_UNAVAILABLE".into(), None, true),
            };
            return One::Member(Box::new(Member { info, answer }));
        }
        let passing = reply.status >= 500;
        let stop = v.get("stop").and_then(|s| s.get("text")).and_then(Value::as_str).map(str::to_string);
        One::None(text("fault").or_else(|| text("error")).unwrap_or(outcome), stop, passing)
    }

    /// The ids from `from` on, until the page has `n` members, the budget has passed, or the list ends. An id with no
    /// value is counted by the page it lies in: one after the page's last member is the next page's, when there is one.
    fn walk(
        &self,
        target: &Target,
        mut ids: Ids,
        open: &[String],
        n: usize,
        now: &str,
        principal: Option<&Principal>,
    ) -> Result<Walk, ErrorCode> {
        let started = Instant::now();
        let mut w = Walk::default();
        // The ids with no value since the last member, and whether one of them may pass.
        let mut tail = Reasons::default();
        let mut tail_passing = false;
        let mut late_tries = 0;
        let key = |args: &Args| -> Vec<Scalar> {
            open.iter().filter_map(|k| args.get(k).and_then(Arg::scalar).cloned()).collect()
        };
        // The key of the last member, and of the last id tried.
        let (mut last, mut tried) = (Vec::new(), Vec::new());
        while let Some(args) = ids.next()? {
            let spent = started.elapsed();
            let late = spent >= self.config.budget;
            if late {
                // At least one id is tried, so that a walk of the pages goes on.
                if !tried.is_empty() && (late_tries == LOOK_AHEAD || spent >= self.config.budget.saturating_add(GRACE))
                {
                    // No member found after the budget: the page ends at the last id tried.
                    w.next = Some(tried);
                    w.cut = true;
                    break;
                }
                late_tries += 1;
            }
            tried = key(&args);
            match self.slice_member(&target.member(args), now, principal) {
                One::Member(m) => {
                    let full = w.members.len() >= n;
                    if full || (late && !w.members.is_empty()) {
                        w.next = Some(last);
                        w.cut = !full;
                        return Ok(w);
                    }
                    w.members.push(*m);
                    move_reasons(&mut w.left_out, &mut tail);
                    w.passing |= std::mem::take(&mut tail_passing);
                    last = tried.clone();
                }
                One::None(why, stop, passing) => {
                    *tail.reasons.entry(why).or_default() += 1;
                    if let Some(text) = stop {
                        *tail.stops.entry(text).or_default() += 1;
                    }
                    tail_passing |= passing;
                }
            }
        }
        move_reasons(&mut w.left_out, &mut tail);
        w.passing |= tail_passing;
        Ok(w)
    }

    /// The answer to a slice of a computed method, in the form asked. `a` is the instant it answers as of.
    pub(crate) fn computed_slice(
        &self,
        target: &Target,
        slice: Slice,
        q: &SliceQuery,
        a: &str,
        now: &str,
        principal: Option<&Principal>,
    ) -> SliceReply {
        let n = match q.form {
            Form::Json => q.limit.unwrap_or(self.config.slice_page).clamp(1, crate::config::MAX_SLICE_PAGE),
            _ => self.whole_slice_page(q),
        };
        let open = slice::open_args(target);
        let bad_cursor = || SliceReply::from(envelope::bad_request_reply(ErrorCode::ParseUri));
        let after = match &q.after {
            None => None,
            Some(c) => match slice::parse_cursor(c).filter(|k| k.len() == open.len()) {
                Some(k) => Some(k),
                None => return bad_cursor(),
            },
        };
        let listed = match Listed::of(target) {
            Ok(l) => l,
            Err(why) => return no_list(target, &why).into(),
        };
        let ids = match Cells::of(target, &listed) {
            Ok(cells) => match after.map_or(Some(0), |k| cells.after(&k, &open)) {
                Some(from) => Ids::Extent(cells, from),
                None => return bad_cursor(),
            },
            // An argument with no ids: a key of a class that lists its objects.
            Err(NoList::NoIds(arg)) => {
                let after = match after.map(|k| typed_cursor(target, &open, k)) {
                    None => None,
                    Some(Some(at)) => Some(at),
                    Some(None) => return bad_cursor(),
                };
                match self.object_cells(target, &listed, arg, a, after, n + 1) {
                    Ok(cells) => Ids::Objects(Box::new(cells)),
                    Err(why) => return no_list(target, &why).into(),
                }
            }
            Err(why) => return no_list(target, &why).into(),
        };
        let w = match self.walk(target, ids, &open, n, now, principal) {
            Ok(w) => w,
            Err(code) => return envelope::error_reply(code).into(),
        };
        // Never a page that hides what it left out: a reason core does not know fails the answer.
        let Reasons { reasons, stops } = w.left_out;
        let left_out = match (!reasons.is_empty()).then(|| LeftOut::with_stops(reasons, stops)).transpose() {
            Ok(o) => o,
            Err(e) => {
                tracing::warn!(target: "datumesh_http", error = %e, "left_out");
                return envelope::error_reply(ErrorCode::EvalUnavailable).into();
            }
        };
        // Immutable only when nothing in it can change: an id with no value may have one later (as `/cell`'s
        // `not_covered`), one that failed may answer at the next try.
        let cache = if target.checks {
            // What the checks say is this reader's.
            Cache::Private
        } else if w.passing {
            Cache::NoStore
        } else if target.asof().is_some_and(|x| x <= now) && left_out.is_none() {
            Cache::Immutable
        } else {
            Cache::Public(self.config.ttl.latest_max_age.as_secs())
        };
        let link = |fmt: &str, k: &[Scalar]| {
            let (o, rest) = (self.config.origin(), target.rest_asof(a));
            let url = format!("{o}/slice/{rest}{fmt}&limit={n}&after={}", slice::cursor(k));
            if target.checks {
                crate::call::with_checks(&url)
            } else {
                url
            }
        };
        if q.form == Form::Json {
            let next = w.next.as_deref().map(|k| link("", k));
            let fn_hash = slice.fn_hash().to_string();
            let members = w.members.into_iter().map(|m| m.answer).collect();
            let mut page = SlicePage::new(slice, members, next);
            if let Some(o) = left_out {
                page = page.with_left_out(o);
            }
            return envelope::answer_reply(&envelope::with_fn_hash(Answer::page(page), Some(&fn_hash)), cache).into();
        }
        let more = w.next.is_some();
        let mut headers = Vec::new();
        if let Some(o) = &left_out {
            headers.push(("x-datumesh-left-out", o.count.to_string()));
            headers.push(("x-datumesh-left-out-reasons", reasons_text(o)));
            if !o.stops.is_empty() {
                headers.push(("x-datumesh-left-out-stops", ascii_json(&counts_json(&o.stops))));
            }
        }
        if more {
            headers.push(("x-datumesh-truncated", "true".to_string()));
        }
        let (body, content_type): (Bytes, _) = if q.form == Form::Csv {
            (slice::csv_rows(&w.members, Member::row, &open).into_bytes().into(), slice::CSV)
        } else {
            let mut extra = Vec::new();
            if let Some(o) = &left_out {
                extra.push(("left_out".to_string(), o.count.to_string()));
                extra.push(("left_out_reasons".to_string(), counts_json(&o.reasons)));
                if !o.stops.is_empty() {
                    extra.push(("left_out_stops".to_string(), counts_json(&o.stops)));
                }
            }
            if more {
                extra.push(("truncated".to_string(), "true".to_string()));
            }
            match slice::arrow_rows(&w.members, Member::row, &open, &slice, a, &target.fn_name(), extra) {
                Ok(b) => (b.into(), slice::ARROW),
                Err(e) => {
                    tracing::warn!(target: "datumesh_http", error = %e, "arrow");
                    return envelope::error_reply(ErrorCode::EvalUnavailable).into();
                }
            }
        };
        let fmt = if q.form == Form::Csv { "&format=csv" } else { "&format=arrow" };
        // As a recorded slice's: a `Link` for a request that names a `limit`; and always for a page the budget cut.
        let next = w.next.as_deref().filter(|_| q.limit.is_some() || w.cut).map(|k| link(fmt, k));
        let reply = Reply { status: 200, body, content_type, cache, canonical: None, retry_after: None };
        SliceReply { reply, next, headers }
    }
}

/// The open arguments a cursor is at; `None` when a value is not of its argument's type.
fn typed_cursor(target: &Target, open: &[String], cursor: Vec<Scalar>) -> Option<Args> {
    let declared = &target.bound.descriptor.signature.args;
    open.iter().zip(cursor).map(|(k, v)| (declared.get(k)?.ty == v.ty()).then(|| (k.clone(), Arg::Value(v)))).collect()
}

/// The refusal of a slice whose cells cannot be listed (5.6): `bad_request` with `E_FORMULA_UNBOUNDED` and, in `detail`,
/// what to do.
fn no_list(target: &Target, why: &NoList) -> Reply {
    let name = target.fn_name();
    let detail = match why {
        NoList::NoIds(arg) => format!(
            "{name} is computed, and its definition lists no ids for the argument {arg}: give the argument a value, or \
             define it again with an extent on {arg} (\"extent\": [\"...\"], or {{\"hi\": ..., \"lo\": ...}}), or, \
             where {arg} is a key of its class, name in the class's extent.objects_from the recorded methods that list its objects"
        ),
        NoList::TooMany => format!(
            "the slice of {name} lists more than {MAX_CELLS} cells by its extent: give one of its open arguments a value"
        ),
        NoList::Broken => return envelope::error_reply(ErrorCode::EvalUnavailable),
        NoList::Failed(code) => return envelope::error_reply(*code),
    };
    // A detail over its 1024 bytes (a very long name) is left out; the code stays.
    match Answer::unbounded_slice(Some(&detail)).or_else(|_| Answer::unbounded_slice(None)) {
        Ok(a) => envelope::answer_reply(&a, Cache::Public(60)),
        Err(_) => envelope::error_reply(ErrorCode::EvalUnavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use datumesh_core::Type;

    fn list(name: &str, v: &[&str]) -> (String, Vec<Scalar>) {
        (name.to_string(), v.iter().map(|x| Scalar::from_lexical(Type::String, x).unwrap()).collect())
    }

    /// The index after a cursor, for a key of the list, one between two, one past the last value of an argument.
    #[test]
    fn a_cursor_finds_its_place() {
        let c = Cells { lists: vec![list("a", &["b", "d"]), list("b", &["x"]), list("c", &["1", "2", "3"])], total: 6 };
        let open = ["a".to_string(), "c".to_string()];
        let at = |a: &str, k: &str| {
            c.after(
                &[Scalar::from_lexical(Type::String, a).unwrap(), Scalar::from_lexical(Type::String, k).unwrap()],
                &open,
            )
        };
        assert_eq!(at("b", "1"), Some(1));
        assert_eq!(at("b", "3"), Some(3));
        assert_eq!(at("b", "0"), Some(0));
        assert_eq!(at("b", "9"), Some(3));
        assert_eq!(at("c", "2"), Some(3));
        assert_eq!(at("d", "2"), Some(5));
        assert_eq!(at("z", "1"), Some(6));
        let args: Vec<String> = (0..6)
            .map(|i| c.args(i).values().filter_map(Arg::scalar).map(Scalar::lexical).collect::<Vec<_>>().join(""))
            .collect();
        assert_eq!(args, ["bx1", "bx2", "bx3", "dx1", "dx2", "dx3"]);
    }
}
