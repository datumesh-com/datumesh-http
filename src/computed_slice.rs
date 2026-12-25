//! A slice of a computed method (a formula, or any function whose `lang` is not `stored`): the ids its definition lists
//! (`extent`, SPEC 15.13 "Extents") in key order, each answered as its own question, as `/cell` answers it: its own fuel,
//! its own receipt, its own trust (5.6; the page claims nothing about a total).
//!
//! **A member without a value does not appear, and the answer says so.** `omitted` is `{"count", "reasons"}` (a name of
//! ours, provisional): how many ids gave no member, and how many for each fault, error code or outcome. It counts **this
//! page**: the ids after the page before it and up to where this page's `next` goes on (to the end of the list when there
//! is no `next`), so the counts of a walk add up to the whole list's. It is absent when none was left out. (datumesh-local's
//! `get` evaluates the whole list for its summary, and its `omitted` counts the whole list.) CSV carries it as the headers
//! `x-datumesh-omitted` (the count) and `x-datumesh-omitted-reasons`, Arrow as the schema metadata `omitted` and
//! `omitted_reasons`.
//!
//! **The time budget** ([`crate::Config::budget`]) cuts a page short, never fails it: the members done, and a `next`. A
//! CSV or Arrow answer with more members after it says so: the `Link` to the next page when a `limit` was named or the
//! budget cut it, and always `x-datumesh-truncated: true` (Arrow: the metadata `truncated`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use datumesh_core::json::{self, Value};
use datumesh_core::{Answer, Arg, Args, ErrorCode, Receipt, Scalar, Slice, SlicePage};
use datumesh_formula::eval::{cmp_scalar, extent_cells, PatternArg, SliceKey};

use crate::call::Target;
use crate::envelope::{self, Bytes, Cache, Reply};
use crate::mesh::{Inner, ReceiptInfo};
use crate::slice::{self, Form, Row, SliceQuery, SliceReply};

/// The most cells a slice of a computed method enumerates (15.13).
const MAX_CELLS: u64 = 1_048_576;
/// The ids tried after the budget has passed, to find whether a member follows, before the page ends where it is.
const LOOK_AHEAD: usize = 256;

/// The ids that gave no member, and why.
#[derive(Clone, Debug, Default)]
pub(crate) struct Omitted {
    count: u64,
    reasons: BTreeMap<String, u64>,
}

impl Omitted {
    fn add(&mut self, reason: String) {
        self.count += 1;
        *self.reasons.entry(reason).or_default() += 1;
    }

    /// Adds what `other` counted, and empties it.
    fn take(&mut self, other: &mut Omitted) {
        let other = std::mem::take(other);
        self.count += other.count;
        for (k, n) in other.reasons {
            *self.reasons.entry(k).or_default() += n;
        }
    }

    fn reasons_value(&self) -> Value {
        Value::Object(self.reasons.iter().map(|(k, n)| (k.clone(), envelope::num(*n))).collect())
    }

    fn to_value(&self) -> Value {
        Value::Object(vec![
            ("count".to_string(), envelope::num(self.count)),
            ("reasons".to_string(), self.reasons_value()),
        ])
    }

    /// The response headers of the CSV and Arrow forms.
    fn headers(&self) -> Vec<(&'static str, String)> {
        if self.count == 0 {
            return Vec::new();
        }
        let reasons: Vec<String> = self.reasons.iter().map(|(k, n)| format!("{k}={n}")).collect();
        vec![("x-datumesh-omitted", self.count.to_string()), ("x-datumesh-omitted-reasons", reasons.join(", "))]
    }
}

/// Why a slice's cells cannot be listed.
enum NoList {
    /// The open argument with no `extent`.
    NoIds(String),
    /// More than [`MAX_CELLS`] cells.
    TooMany,
    /// The descriptor's extent does not read.
    Broken,
}

/// The cells of a computed method's slice, by index in key order (15.13: the arguments in ascending name order, the last
/// moving fastest), without holding them all.
struct Cells {
    lists: Vec<(String, Vec<Scalar>)>,
    total: u64,
}

impl Cells {
    fn of(target: &Target) -> Result<Cells, NoList> {
        let descriptor = target.bound.descriptor.to_value();
        let f = datumesh_formula::Function::from_value(&descriptor).map_err(|_| NoList::Broken)?;
        let mut lists = Vec::with_capacity(target.cell.args.len());
        let mut total: u64 = 1;
        for (name, a) in &target.cell.args {
            let values = match a {
                Arg::Value(v) => vec![v.clone()],
                Arg::Slice => {
                    if f.signature.args.get(name).is_none_or(|d| d.extent.is_none()) {
                        return Err(NoList::NoIds(name.clone()));
                    }
                    let one = SliceKey {
                        name: target.fn_name(),
                        args: [(name.clone(), PatternArg::Open)].into_iter().collect(),
                    };
                    let cells = extent_cells(&f, &one).map_err(|c| match c {
                        datumesh_formula::Code::Unbounded => NoList::TooMany,
                        _ => NoList::Broken,
                    })?;
                    cells.into_iter().filter_map(|mut c| c.remove(name)).collect()
                }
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
    omitted: Omitted,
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
    /// The reason, and whether it may pass.
    None(String, bool),
}

impl Inner {
    /// One id of the slice, answered as `/cell` answers it.
    fn slice_member(&self, target: &Target, now: &str) -> One {
        let reply = self.answer_target(target, now, false, false);
        let Ok(v) = json::parse(&reply.body) else { return One::None("E_EVAL_UNAVAILABLE".into(), true) };
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let outcome = text("outcome").unwrap_or_default();
        if matches!(outcome.as_str(), "ok" | "stale") {
            let info = v
                .get("receipt")
                .and_then(|r| Receipt::from_json(&r.to_jcs()).ok())
                .and_then(|r| self.receipt_info(&crate::publish::receipt_json(&r)));
            let Some(info) = info else { return One::None("E_EVAL_UNAVAILABLE".into(), true) };
            let answer = if outcome == "stale" {
                let age = v.get("age_seconds").and_then(Value::as_number_text).and_then(|t| t.parse().ok());
                Answer::stale(info.parsed.clone(), info.trust, age.unwrap_or(0))
            } else {
                Answer::ok(info.parsed.clone(), info.trust)
            };
            let answer = envelope::with_fn_hash(answer, Some(&info.parsed.cell().fn_hash));
            return One::Member(Box::new(Member { info, answer }));
        }
        let passing = reply.status >= 500;
        One::None(text("fault").or_else(|| text("error")).unwrap_or(outcome), passing)
    }

    /// The ids from `from` on, until the page has `n` members, the budget has passed, or the list ends. An id with no
    /// value is counted by the page it lies in: one after the page's last member is the next page's, when there is one.
    fn walk(&self, target: &Target, cells: &Cells, open: &[String], from: u64, n: usize, now: &str) -> Walk {
        let started = Instant::now();
        let mut w = Walk::default();
        // The ids with no value since the last member, and whether one of them may pass.
        let mut tail = Omitted::default();
        let mut tail_passing = false;
        let mut late_tries = 0;
        let key = |i: u64| -> Vec<Scalar> {
            let args = cells.args(i);
            open.iter().filter_map(|k| args.get(k).and_then(Arg::scalar).cloned()).collect()
        };
        let mut last = from;
        for i in from..cells.total {
            let late = started.elapsed() >= self.config.budget;
            if late {
                if late_tries == LOOK_AHEAD {
                    // No member found after the budget: the page ends at the last id tried.
                    w.next = Some(key(i - 1));
                    w.cut = true;
                    break;
                }
                late_tries += 1;
            }
            match self.slice_member(&target.member(cells.args(i)), now) {
                One::Member(m) => {
                    let full = w.members.len() >= n;
                    if full || (late && !w.members.is_empty()) {
                        w.next = Some(key(last));
                        w.cut = !full;
                        return w;
                    }
                    w.members.push(*m);
                    w.omitted.take(&mut tail);
                    w.passing |= std::mem::take(&mut tail_passing);
                    last = i;
                }
                One::None(why, passing) => {
                    tail.add(why);
                    tail_passing |= passing;
                }
            }
        }
        w.omitted.take(&mut tail);
        w.passing |= tail_passing;
        w
    }

    /// The answer to a slice of a computed method, in the form asked. `a` is the instant it answers as of.
    pub(crate) fn computed_slice(
        &self,
        target: &Target,
        slice: Slice,
        q: &SliceQuery,
        a: &str,
        now: &str,
    ) -> SliceReply {
        let cells = match Cells::of(target) {
            Ok(c) => c,
            Err(why) => return no_list(target, &why).into(),
        };
        let open = slice::open_args(target);
        let from = match &q.after {
            None => 0,
            Some(c) => {
                let key = slice::parse_cursor(c).filter(|k| k.len() == open.len());
                match key.and_then(|k| cells.after(&k, &open)) {
                    Some(i) => i,
                    None => return envelope::bad_request_reply(ErrorCode::ParseUri).into(),
                }
            }
        };
        let n = match q.form {
            Form::Json => q.limit.unwrap_or(self.config.slice_page).clamp(1, crate::config::MAX_SLICE_PAGE),
            _ => self.whole_slice_page(q),
        };
        let w = self.walk(target, &cells, &open, from, n, now);
        // Immutable only when nothing in it can change: an id with no value may have one later (as `/cell`'s
        // `not_covered`), one that failed may answer at the next try.
        let cache = if w.passing {
            Cache::NoStore
        } else if target.asof().is_some_and(|x| x <= now) && w.omitted.count == 0 {
            Cache::Immutable
        } else {
            Cache::Public(self.config.ttl.latest_max_age.as_secs())
        };
        let link = |fmt: &str, k: &[Scalar]| {
            let (o, rest) = (self.config.origin(), target.rest_asof(a));
            format!("{o}/slice/{rest}{fmt}&limit={n}&after={}", slice::cursor(k))
        };
        if q.form == Form::Json {
            let next = w.next.as_deref().map(|k| link("", k));
            let fn_hash = slice.fn_hash().to_string();
            let members = w.members.into_iter().map(|m| m.answer).collect();
            let page = Answer::page(SlicePage::new(slice, members, next));
            let mut v = envelope::with_fn_hash(page, Some(&fn_hash)).to_value();
            if let (Value::Object(m), true) = (&mut v, w.omitted.count > 0) {
                m.push(("omitted".to_string(), w.omitted.to_value()));
            }
            return Reply::json(200, v.to_jcs(), cache).into();
        }
        let more = w.next.is_some();
        let mut headers = w.omitted.headers();
        if more {
            headers.push(("x-datumesh-truncated", "true".to_string()));
        }
        let (body, content_type): (Bytes, _) = if q.form == Form::Csv {
            (slice::csv_rows(&w.members, Member::row, &open).into_bytes().into(), slice::CSV)
        } else {
            let mut extra = Vec::new();
            if w.omitted.count > 0 {
                let reasons = String::from_utf8(w.omitted.reasons_value().to_jcs()).unwrap_or_default();
                extra.push(("omitted".to_string(), w.omitted.count.to_string()));
                extra.push(("omitted_reasons".to_string(), reasons));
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

/// The refusal of a slice whose cells cannot be listed: `bad_request` with `E_FORMULA_UNBOUNDED` (15.13's code) and, in
/// `detail`, what to do. Neither is a member or a code of 5.5's `bad_request`, so a checking client reports it as a
/// malformed envelope: an error either way, as the `E_EVAL_UNAVAILABLE` it replaces was.
fn no_list(target: &Target, why: &NoList) -> Reply {
    let name = target.fn_name();
    let detail = match why {
        NoList::NoIds(arg) => format!(
            "{name} is computed, and its definition lists no ids for the argument {arg}: give the argument a value, or \
             define {name} again with an extent on {arg} (\"extent\": [\"...\"], or {{\"hi\": ..., \"lo\": ...}})"
        ),
        NoList::TooMany => {
            format!("the slice of {name} lists more than {MAX_CELLS} cells by its extent: give one of its open arguments a value")
        }
        NoList::Broken => return envelope::error_reply(ErrorCode::EvalUnavailable),
    };
    let s = |t: &str| Value::String(t.to_string());
    let body = Value::Object(vec![
        ("detail".to_string(), s(&detail)),
        ("error".to_string(), s("E_FORMULA_UNBOUNDED")),
        ("outcome".to_string(), s("bad_request")),
    ]);
    Reply::json(400, body.to_jcs(), Cache::Public(60))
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
