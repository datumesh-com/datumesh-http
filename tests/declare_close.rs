//! http (class-over), `declare_entry` / `declare_at` and `datumesh-mesh declare`: `--valid-to` CLOSES the entry that is open (SPEC 9.2: an
//! entry is never removed, only closed; D96: closing records no start, so it does not backdate). A standing-go test; provisional;
//! written, not compiled or run. The fixtures are rule_a.rs's (`Lite`, `FixedClock` at NOW = 2026-11-15T12:00:00.000000Z); the command
//! is run on a PostgreSQL database of its own as p061_keygen.rs does. Every case is run twice on twin stores, once through `declare_entry`
//! and once through `declare_at`, and the two must agree (the same `what` or the same refusal, the same document bytes). In every case
//! the document's keys and the declarations of other functions are checked untouched.
//!
//! The rule: an end is moved EARLIER, never later. `valid_to` = T alone acts on the entries of the function and licence that LAST BEYOND T
//! (begun before T, with no end or a later one).
//!
//! 1. One such entry ends at T (`Closed`; `old_end` its former end, none when it had none), its start unchanged; again with the same end:
//!    `Unchanged`, the same bytes; two functions or two licences: only the right entry changes.
//! 2. Several (an endless one beside one with a later end included): `SeveralOpen` with their starts, nothing written; with `valid_from`
//!    naming one, that one only.
//! 3. None lasts beyond T: nothing, or only ended ones: [now, T) is added.
//! 4. `valid_from` = an entry's own (past) start: with `valid_to` `Closed`, without it `Unchanged`; a past start no entry has:
//!    `StartBeforeNow`, with or without `valid_to`.
//! 5. An end later than the entry has: with its `valid_from`, refused (`Key`), nothing written; `valid_to` alone: a new entry is added; an
//!    entry ending exactly at T: `Unchanged`; an earlier end: `Closed` with `old_end`.
//! 6. `valid_to` before now: `EndBeforeNow` in every form. An entry that begins at or after T does not count (closed and to be opened again:
//!    the first is closed, the second untouched); named by its own `valid_from` with an end at or before its start: refused (`Key`).
//! 7. Through the command: one JSON object, `"declaration":"closed"`, one entry, `open_now` true, `old_valid_to` only when an end was moved;
//!    two open entries: exit not 0, both starts on standard error, nothing written.
//! 8. A figure's side: a receipt issued before the new end stays entitled by `check_entitlement`, one issued after it is not.

mod common;

use std::process::Output;

use common::lite::*;
use common::*;
use datumesh_core::json::{self, Value};
use datumesh_core::{check_entitlement, Declaration, KeyDocument, Receipt};
use datumesh_http::keydoc::{declare_at, declare_entry, with_declaration, DeclareError, Declared, DeclaredEntry};
use datumesh_store::Store;

const F: &str = "mesh-test.datumesh.com/scratch/level";
const G: &str = "mesh-test.datumesh.com/scratch/other";
const L1: &str = "https://mesh-test.datumesh.com/licences/restricted-test";
const L2: &str = "https://mesh-test.datumesh.com/licences/second-test";
/// Entries begun long before NOW.
const S0: &str = "2026-09-01T00:00:00.000000Z";
const S1: &str = "2026-08-01T00:00:00.000000Z";
const S2: &str = "2026-10-01T00:00:00.000000Z";
const PAST: &str = "2026-11-15T11:59:59.999999Z";
const LATER: &str = "2026-11-16T00:00:00.000000Z";
const K0: &str = "2026-01-01T00:00:00.000000Z";
const E: &str = "2026-12-01T00:00:00.000000Z";
const EARLIER_THAN_E: &str = "2026-11-20T00:00:00.000000Z";
const LATER_THAN_E: &str = "2026-12-15T00:00:00.000000Z";
/// An entry that has not begun.
const NOT_BEGUN: &str = "2026-12-01T00:00:00.000000Z";
/// A later end than any clock of the command's tests.
const FAR: &str = "2030-01-01T00:00:00.000000Z";

type Spec = (&'static str, &'static str, &'static str, Option<&'static str>);

/// Two stores with the same key document and declarations `setup` as (function, licence, from, to).
struct Pair {
    entry: Lite,
    at: Lite,
}

fn built(label: &str, setup: &[Spec]) -> Lite {
    let lite = Lite::new(label);
    let mut doc = lite.store.namespace(HOST).unwrap().unwrap().keydoc;
    for (f, l, from, to) in setup {
        doc = with_declaration(HOST, &doc, f, l, from, *to).unwrap().0;
    }
    lite.store.put_namespace(HOST, &doc, K_FROM).unwrap();
    lite
}

fn doc(l: &Lite) -> Vec<u8> {
    l.store.namespace(HOST).unwrap().unwrap().keydoc
}

fn entries(l: &Lite, f: &str) -> Vec<Declaration> {
    let d = KeyDocument::from_json(HOST, &doc(l)).unwrap().declarations;
    d.map(|d| d.get(f).to_vec()).unwrap_or_default()
}

fn keys_of(l: &Lite) -> Vec<u8> {
    json::parse(&doc(l)).unwrap().get("keys").unwrap().to_jcs()
}

fn decl(licence: &str, from: &str, to: Option<&str>) -> Declaration {
    Declaration::new(licence, from, to).unwrap()
}

impl Pair {
    fn new(label: &str, setup: &[Spec]) -> Pair {
        Pair { entry: built(&format!("dc-{label}-e"), setup), at: built(&format!("dc-{label}-a"), setup) }
    }

    /// The call on both twins: the two must agree; the keys and every other function's entries are untouched. The `declare_entry`
    /// result, and the document before.
    fn call(
        &self,
        f: &str,
        licence: &str,
        from: Option<&str>,
        to: Option<&str>,
    ) -> (Result<DeclaredEntry, DeclareError>, Vec<u8>) {
        let before = doc(&self.entry);
        let keys = keys_of(&self.entry);
        let others: Vec<(&str, Vec<Declaration>)> =
            [F, G].iter().filter(|g| **g != f).map(|g| (*g, entries(&self.entry, g))).collect();
        let clock = FixedClock(NOW);
        let a = declare_entry(&*self.entry.store, HOST, f, licence, from, to, &clock);
        let b = declare_at(&*self.at.store, HOST, f, licence, from, to, &clock);
        match (&a, &b) {
            (Ok(x), Ok(y)) => assert_eq!(x.what, *y, "declare_at and declare_entry disagree on what happened"),
            (Err(x), Err(y)) => {
                assert_eq!(x.to_string(), y.to_string(), "declare_at and declare_entry refuse differently")
            }
            _ => panic!("declare_at and declare_entry disagree: {a:?} against {b:?}"),
        }
        assert_eq!(doc(&self.entry), doc(&self.at), "the twins' documents differ");
        assert_eq!(keys_of(&self.entry), keys, "the keys changed");
        for (g, e) in &others {
            assert_eq!(&entries(&self.entry, g), e, "the declarations of {g} changed");
        }
        if a.is_err() {
            assert_eq!(doc(&self.entry), before, "a refusal wrote something");
        }
        (a, before)
    }
}

/// 1. `valid_to` alone closes the one open entry; again with the same end: unchanged, the same bytes; the other function and licence
///    are not touched.
#[test]
fn a_valid_to_alone_closes_the_open_entry_and_again_changes_nothing() {
    let p = Pair::new("one", &[(F, L1, S0, None), (G, L1, S0, None), (F, L2, S0, None)]);
    let (r, _) = p.call(F, L1, None, Some(LATER));
    let r = r.unwrap();
    assert_eq!(r.what, Declared::Closed);
    assert_eq!(r.entry, decl(L1, S0, Some(LATER)), "the SAME entry has the end, its start unchanged");
    assert_eq!(r.old_end, None, "it had no end");
    let mine: Vec<Declaration> = entries(&p.entry, F).into_iter().filter(|e| e.licence == L1).collect();
    assert_eq!(mine, vec![decl(L1, S0, Some(LATER))], "still one entry of this licence");
    assert_eq!(entries(&p.entry, F).len(), 2, "the other licence's entry is still there");
    assert!(entries(&p.entry, F).contains(&decl(L2, S0, None)), "the other licence is untouched");
    assert_eq!(entries(&p.entry, G), vec![decl(L1, S0, None)], "the other function is untouched");
    let (again, before) = p.call(F, L1, None, Some(LATER));
    assert_eq!(again.unwrap().what, Declared::Unchanged);
    assert_eq!(doc(&p.entry), before, "byte for byte");
}

/// 2. Two open entries: `valid_to` alone is refused naming both starts; with the start of one it closes that one only.
#[test]
fn several_open_entries_need_the_start_of_the_one_to_close() {
    let p = Pair::new("several", &[(F, L1, S1, None), (F, L1, S2, None)]);
    let (r, _) = p.call(F, L1, None, Some(LATER));
    match r {
        Err(DeclareError::SeveralOpen { starts, .. }) => {
            let mut starts = starts;
            starts.sort();
            assert_eq!(starts, vec![S1.to_string(), S2.to_string()]);
        }
        other => panic!("{other:?}"),
    }
    let (r, _) = p.call(F, L1, Some(S1), Some(LATER));
    assert_eq!(r.unwrap().what, Declared::Closed);
    let es = entries(&p.entry, F);
    assert!(es.contains(&decl(L1, S1, Some(LATER))), "{es:?}");
    assert!(es.contains(&decl(L1, S2, None)), "the other stays open: {es:?}");
    assert_eq!(es.len(), 2);
}

/// 2. An endless entry beside one with a later end: both last beyond T, so it is refused too; the named one is moved and says its old end.
#[test]
fn an_endless_entry_beside_one_with_a_later_end_is_several() {
    let p = Pair::new("beside", &[(F, L1, S1, None), (F, L1, S2, Some(E))]);
    let (r, _) = p.call(F, L1, None, Some(LATER));
    match r {
        Err(DeclareError::SeveralOpen { starts, .. }) => {
            let mut starts = starts;
            starts.sort();
            assert_eq!(starts, vec![S1.to_string(), S2.to_string()]);
        }
        other => panic!("{other:?}"),
    }
    let (r, _) = p.call(F, L1, Some(S2), Some(LATER));
    let r = r.unwrap();
    assert_eq!((r.what, r.old_end.as_deref()), (Declared::Closed, Some(E)));
    let es = entries(&p.entry, F);
    assert!(es.contains(&decl(L1, S2, Some(LATER))) && es.contains(&decl(L1, S1, None)), "{es:?}");
}

/// 3. No entry, or only ended ones: `valid_to` alone adds an entry from now.
#[test]
fn with_nothing_open_a_valid_to_alone_adds_an_entry_from_now() {
    let p = Pair::new("none", &[]);
    let (r, _) = p.call(F, L1, None, Some(LATER));
    let r = r.unwrap();
    assert_eq!((r.what, r.entry), (Declared::Added, decl(L1, NOW, Some(LATER))));
    let p = Pair::new("ended", &[(F, L1, "2026-08-01T00:00:00.000000Z", Some(S0))]);
    let (r, _) = p.call(F, L1, None, Some(LATER));
    let r = r.unwrap();
    assert_eq!((r.what, r.entry), (Declared::Added, decl(L1, NOW, Some(LATER))));
    assert_eq!(entries(&p.entry, F).len(), 2);
}

/// 4. The entry's own past start: closing records no start; a past start that no entry has is refused.
#[test]
fn the_start_of_an_entry_there_is_may_be_past_and_no_other_may() {
    let p = Pair::new("start", &[(F, L1, S0, None)]);
    let (r, _) = p.call(F, L1, Some(S0), None);
    assert_eq!(r.unwrap().what, Declared::Unchanged, "the same start of an open entry, no end");
    let (r, _) = p.call(F, L1, Some("2026-09-02T00:00:00.000000Z"), None);
    assert!(matches!(r, Err(DeclareError::StartBeforeNow { .. })), "{r:?}");
    let (r, _) = p.call(F, L1, Some("2026-09-02T00:00:00.000000Z"), Some(LATER));
    assert!(matches!(r, Err(DeclareError::StartBeforeNow { .. })), "{r:?}");
    let (r, _) = p.call(F, L1, Some(S0), Some(LATER));
    let r = r.unwrap();
    assert_eq!((r.what, r.entry), (Declared::Closed, decl(L1, S0, Some(LATER))));
}

/// 5. An end is moved earlier, never later: an earlier end closes with `old_end`; the same is unchanged; a later one with the entry's own
///    start is refused and with `valid_to` alone adds an entry.
#[test]
fn an_end_is_moved_earlier_and_never_later() {
    let p = Pair::new("earlier", &[(F, L1, S0, Some(E))]);
    let (r, _) = p.call(F, L1, None, Some(EARLIER_THAN_E));
    let r = r.unwrap();
    assert_eq!(
        (r.what, r.old_end.as_deref(), r.entry),
        (Declared::Closed, Some(E), decl(L1, S0, Some(EARLIER_THAN_E)))
    );
    let p = Pair::new("same", &[(F, L1, S0, Some(E))]);
    let (r, _) = p.call(F, L1, None, Some(E));
    let r = r.unwrap();
    assert_eq!((r.what, r.old_end), (Declared::Unchanged, None));
    let (r, _) = p.call(F, L1, Some(S0), Some(LATER_THAN_E));
    assert!(matches!(r, Err(DeclareError::Key(_))), "a later end with the entry's start: {r:?}");
    let (r, _) = p.call(F, L1, None, Some(LATER_THAN_E));
    assert_eq!(r.unwrap().what, Declared::Added);
    assert!(entries(&p.entry, F).contains(&decl(L1, S0, Some(E))), "the first entry is as it was");
    assert_eq!(entries(&p.entry, F).len(), 2);
}

/// 6. An end before now is refused in every form; an entry that begins at or after T does not count; an end at or before a named entry's
///    start is refused by the document.
#[test]
fn an_end_before_now_is_refused_and_an_entry_beginning_later_is_left_alone() {
    let p = Pair::new("past", &[(F, L1, S0, None)]);
    for from in [None, Some(S0), Some(NOT_BEGUN)] {
        let (r, _) = p.call(F, L1, from, Some(PAST));
        assert!(matches!(r, Err(DeclareError::EndBeforeNow { .. })), "from {from:?}: {r:?}");
    }
    // Closed, and to be opened again later: the first is closed, the second untouched.
    let p = Pair::new("again", &[(F, L1, S0, None), (F, L1, NOT_BEGUN, None)]);
    let (r, _) = p.call(F, L1, None, Some(LATER));
    assert_eq!(r.unwrap().what, Declared::Closed);
    let es = entries(&p.entry, F);
    assert!(es.contains(&decl(L1, S0, Some(LATER))) && es.contains(&decl(L1, NOT_BEGUN, None)), "{es:?}");
    // Named by its own start, with an end before it.
    let p = Pair::new("unbegun", &[(F, L1, NOT_BEGUN, None)]);
    let (r, _) = p.call(F, L1, Some(NOT_BEGUN), Some(EARLIER_THAN_E));
    assert!(matches!(r, Err(DeclareError::Key(_))), "{r:?}");
}

/// 8. A figure's side: a receipt issued before the new end stays entitled, one issued after it is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_receipt_issued_before_the_new_end_stays_entitled_and_one_after_it_is_not() {
    const SEPT_NOW: &str = "2026-09-20T00:00:00.000000Z";
    const NEW_END: &str = "2026-10-01T00:00:00.000000Z";
    let node = Node::start(H, |_| {}).await;
    node.stored(F, r#"{"args":{},"order":[],"returns":{"type":"number","unit":"EUR"}}"#);
    let (before, after) = bl(|| {
        let key = node.key.clone();
        let a = node.put_value_licensed(&key, F, &args(&[]), n("1"), "2026-09-15T00:00:00.000000Z", L1);
        let b = node.put_value_licensed(&key, F, &args(&[]), n("2"), "2026-10-15T00:00:00.000000Z", L1);
        let get = |h: &str| Receipt::from_json(&node.store.receipt(h).unwrap()).unwrap();
        let d = node.store.namespace(H).unwrap().unwrap().keydoc;
        let d = with_declaration(H, &d, F, L1, S0, None).unwrap().0;
        node.store.put_namespace(H, &d, K0).unwrap();
        let done = declare_entry(&*node.store, H, F, L1, None, Some(NEW_END), &FixedClock(SEPT_NOW)).unwrap();
        assert_eq!(done.what, Declared::Closed);
        (get(&a), get(&b))
    });
    let k = bl(|| KeyDocument::from_json(H, &node.store.namespace(H).unwrap().unwrap().keydoc).unwrap());
    assert!(check_entitlement(&before, [L1], &k).unwrap().entitled, "issued {} before the end", before.issued());
    assert!(!check_entitlement(&after, [L1], &k).unwrap().entitled, "issued {} after the end", after.issued());
}

// ----------------------------------------------------------------------------------------------- the command

const H: &str = "mesh-test.datumesh.com";

struct Fx {
    db: TestDb,
}

impl Fx {
    /// A database whose key document of `H` holds the entries `setup` (function, licence, from).
    fn new(setup: &[(&str, &str, &str, Option<&str>)]) -> Fx {
        let db = TestDb::migrated();
        let mut d = key_doc(H, &key_for(H));
        for (f, l, from, to) in setup {
            d = with_declaration(H, &d, f, l, from, *to).unwrap().0;
        }
        bl(|| db.store(2).put_namespace(H, &d, KEY_FROM).unwrap());
        Fx { db }
    }

    fn declare(&self, extra: &[&str]) -> Output {
        let mut args = vec!["declare", "--fn", F, "--licence", L1];
        args.extend_from_slice(extra);
        std::process::Command::new(env!("CARGO_BIN_EXE_datumesh-mesh"))
            .args(&args)
            .env("DATABASE_URL", self.db.url())
            .env("DATUMESH_HOST", H)
            .output()
            .unwrap()
    }

    fn doc(&self) -> Vec<u8> {
        bl(|| self.db.store(2).namespace(H).unwrap().unwrap().keydoc)
    }
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// 7. Declare, then declare `--valid-to` a minute ahead: one entry, closed, open now; the stored document has one entry, closed.
#[test]
fn the_command_closes_the_entry_and_says_it_is_open_until_the_end() {
    let f = Fx::new(&[]);
    let o = f.declare(&[]);
    assert!(o.status.success(), "{}", text(&o));
    let first: Value = json::parse(String::from_utf8_lossy(&o.stdout).trim().as_bytes()).unwrap();
    let start = first.get("valid_from").and_then(Value::as_str).unwrap().to_string();
    let end = plus(&now(), 60_000_000);
    let o = f.declare(&["--valid-to", &end]);
    assert!(o.status.success(), "{}", text(&o));
    let v: Value = json::parse(String::from_utf8_lossy(&o.stdout).trim().as_bytes())
        .unwrap_or_else(|e| panic!("not one JSON object ({e:?}): {}", text(&o)));
    assert_eq!(v.get("declaration").and_then(Value::as_str), Some("closed"), "{}", text(&o));
    assert_eq!(v.get("valid_from").and_then(Value::as_str), Some(start.as_str()), "the entry's own start");
    assert_eq!(v.get("valid_to").and_then(Value::as_str), Some(end.as_str()));
    let Some(Value::Array(es)) = v.get("entries") else { panic!("no entries: {}", text(&o)) };
    assert_eq!(es.len(), 1, "exactly one entry: {}", text(&o));
    assert!(v.get("old_valid_to").is_none(), "it had no end: {}", text(&o));
    assert_eq!(es[0].get("open_now").map(|b| b.to_jcs()), Some(b"true".to_vec()), "{}", text(&o));
    let kd = KeyDocument::from_json(H, &f.doc()).unwrap();
    assert_eq!(kd.declarations.unwrap().get(F).to_vec(), vec![decl(L1, &start, Some(&end))]);
}

/// 7. Two open entries: the command exits not 0, says both starts, writes nothing.
#[test]
fn the_command_refuses_when_two_entries_are_open_and_names_their_starts() {
    let f = Fx::new(&[(F, L1, S1, None), (F, L1, S2, None)]);
    let before = f.doc();
    let o = f.declare(&["--valid-to", &plus(&now(), 60_000_000)]);
    assert_ne!(o.status.code(), Some(0), "{}", text(&o));
    let err = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(err.contains(S1) && err.contains(S2), "both starts on standard error: {err}");
    assert_eq!(f.doc(), before, "nothing written");
}

/// 7. An end moved earlier: the command says the old end in `old_valid_to`.
#[test]
fn the_command_says_the_end_it_moved() {
    let f = Fx::new(&[(F, L1, S0, Some(FAR))]);
    let end = plus(&now(), 60_000_000);
    let o = f.declare(&["--valid-to", &end]);
    assert!(o.status.success(), "{}", text(&o));
    let v: Value = json::parse(String::from_utf8_lossy(&o.stdout).trim().as_bytes()).unwrap();
    assert_eq!(v.get("declaration").and_then(Value::as_str), Some("closed"), "{}", text(&o));
    assert_eq!(v.get("old_valid_to").and_then(Value::as_str), Some(FAR), "{}", text(&o));
    assert_eq!(v.get("valid_to").and_then(Value::as_str), Some(end.as_str()));
    let kd = KeyDocument::from_json(H, &f.doc()).unwrap();
    assert_eq!(kd.declarations.unwrap().get(F).to_vec(), vec![decl(L1, S0, Some(&end))]);
}
