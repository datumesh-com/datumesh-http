//! http 0.6.1, CONTRACT-patch-0.6.1 item 5: `datumesh-mesh keygen --publish` never ends an open key unless told
//! to. Written first; FAIL until then (the tests marked "passes today" pin today's behaviour where 5b and 5d keep
//! it).
//!
//! An open key: one with no `valid_to`, or a `valid_to` later than the new key's `valid_from`. The binary runs
//! against a database of its own (`DATABASE_URL`) with `DATUMESH_HOST`; the key document is read back from it.

mod common;

use std::path::PathBuf;
use std::process::Output;

use common::*;
use datumesh_core::json::{self, Value};

const H: &str = "keys.example";
/// The new key's `valid_from` in these tests (later than every key of the fixtures).
const FROM: &str = "2030-01-01T00:00:00.000000Z";

struct Fx {
    db: TestDb,
    dir: PathBuf,
}

impl Fx {
    /// A database whose key document of `H` is `doc` (none: no document).
    fn new(what: &str, doc: Option<Vec<u8>>) -> Fx {
        let db = TestDb::migrated();
        if let Some(d) = doc {
            bl(|| db.store(2).put_namespace(H, &d, KEY_FROM).unwrap());
        }
        let dir = std::env::temp_dir().join(format!("p061-keygen-{what}-{}-{}", std::process::id(), db.name));
        std::fs::create_dir_all(&dir).unwrap();
        Fx { db, dir }
    }

    fn out(&self) -> PathBuf {
        self.dir.join("new.key")
    }

    fn keygen(&self, extra: &[&str]) -> Output {
        let out = self.out();
        let mut args: Vec<&str> = vec!["keygen", "--out", out.to_str().unwrap(), "--publish", "--valid-from", FROM];
        args.extend_from_slice(extra);
        std::process::Command::new(env!("CARGO_BIN_EXE_datumesh-mesh"))
            .args(&args)
            .env("DATABASE_URL", self.db.url())
            .env("DATUMESH_HOST", H)
            .output()
            .unwrap()
    }

    fn doc(&self) -> Option<Vec<u8>> {
        bl(|| self.db.store(2).namespace(H).unwrap().map(|n| n.keydoc))
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// The keys of a key document: (id, valid_from, valid_to).
fn keys(doc: &[u8]) -> Vec<(String, String, Option<String>)> {
    let v = json::parse(doc).unwrap();
    let Some(Value::Array(ks)) = v.get("keys") else { panic!("no keys") };
    ks.iter()
        .map(|k| {
            let s = |n: &str| k.get(n).and_then(Value::as_str).map(str::to_string);
            (s("id").unwrap(), s("valid_from").unwrap(), s("valid_to"))
        })
        .collect()
}

/// A key document of `H` with `key` from KEY_FROM and an end `valid_to`, if any.
fn doc_with(key: &datumesh_core::SigningKey, valid_to: Option<&str>) -> Vec<u8> {
    let mut entry = vec![
        ("alg".to_string(), Value::String("ed25519".into())),
        ("id".to_string(), Value::String(key.key_id().to_string())),
        ("public".to_string(), Value::String(datumesh_core::lexical::to_hex(&key.public_key()))),
        ("valid_from".to_string(), Value::String(KEY_FROM.into())),
    ];
    if let Some(t) = valid_to {
        entry.push(("valid_to".to_string(), Value::String(t.into())));
    }
    Value::Object(vec![
        ("host".into(), Value::String(H.into())),
        ("keys".into(), Value::Array(vec![Value::Object(entry)])),
        ("proto".into(), Value::String("datumesh/1".into())),
    ])
    .to_jcs()
}

/// The new key's id, from the command's `key id <id> public ...` line.
fn new_id(o: &Output) -> String {
    let out = String::from_utf8_lossy(&o.stdout);
    out.split_whitespace().skip_while(|w| *w != "id").nth(1).unwrap_or_else(|| panic!("no key id: {}", text(o))).into()
}

/// Item 5a: with `--publish` and an open key (no `valid_to`) in the namespace's key document, the command changes
/// nothing (the document's bytes; no key file is left), prints the open key's id and `valid_from`, names `--rotate`
/// and `--add`, and exits 2.
/// Today: exits 0, the open key ended at the new key's `valid_from`.
#[test]
fn p061_5a_an_open_key_warns_and_stops() {
    let old = key_for(H);
    let before = key_doc(H, &old);
    let f = Fx::new("open", Some(before.clone()));
    let o = f.keygen(&[]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert_eq!(f.doc().as_deref(), Some(before.as_slice()), "the key document is unchanged");
    assert!(!f.out().exists(), "no key file is left by a command that changed nothing");
    let t = text(&o);
    assert!(t.contains(old.key_id()), "names the open key: {t}");
    assert!(t.contains(KEY_FROM), "and its valid_from: {t}");
    assert!(t.contains("--rotate") && t.contains("--add"), "says to pass --rotate or --add: {t}");
}

/// Item 5a: a key whose `valid_to` is later than the new key's `valid_from` is open too: warn and stop (exit 2).
/// Today: exits 0, its `valid_to` moved earlier, to the new key's `valid_from`.
#[test]
fn p061_5a_a_key_ending_later_is_open_too() {
    let old = key_for(H);
    let before = doc_with(&old, Some("2099-01-01T00:00:00.000000Z"));
    let f = Fx::new("later", Some(before.clone()));
    let o = f.keygen(&[]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert_eq!(f.doc().as_deref(), Some(before.as_slice()));
    assert!(text(&o).contains(old.key_id()));
}

/// Item 5b: `--rotate` is today's behaviour: the new key is added and each open key ends at its `valid_from`.
/// Passes today (the option is ignored and rotation is the default); pinned so the change keeps it.
#[test]
fn p061_5b_rotate_ends_the_open_keys_at_the_new_valid_from() {
    let old = key_for(H);
    let f = Fx::new("rotate", Some(key_doc(H, &old)));
    let o = f.keygen(&["--rotate"]);
    assert!(o.status.success(), "{}", text(&o));
    let id = new_id(&o);
    let ks = keys(&f.doc().unwrap());
    assert!(ks.contains(&(old.key_id().to_string(), KEY_FROM.to_string(), Some(FROM.to_string()))), "{ks:?}");
    assert!(ks.contains(&(id, FROM.to_string(), None)), "{ks:?}");
    assert_eq!(ks.len(), 2);
    assert!(f.out().exists());
}

/// Item 5c: `--add` adds the new key and ends none: two open keys.
/// Today: the old key is ended (the option is ignored).
#[test]
fn p061_5c_add_ends_no_key() {
    let old = key_for(H);
    let f = Fx::new("add", Some(key_doc(H, &old)));
    let o = f.keygen(&["--add"]);
    assert!(o.status.success(), "{}", text(&o));
    let id = new_id(&o);
    let ks = keys(&f.doc().unwrap());
    assert!(ks.contains(&(old.key_id().to_string(), KEY_FROM.to_string(), None)), "the old key stays open: {ks:?}");
    assert!(ks.contains(&(id, FROM.to_string(), None)), "{ks:?}");
    assert_eq!(ks.len(), 2);
}

/// Item 5d: `--rotate` with `--add` is a usage error: non-zero, nothing changed, no key file, both options named.
/// Today: exits 0 and rotates.
#[test]
fn p061_5d_rotate_with_add_is_a_usage_error() {
    let old = key_for(H);
    let before = key_doc(H, &old);
    let f = Fx::new("both", Some(before.clone()));
    let o = f.keygen(&["--rotate", "--add"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert_eq!(f.doc().as_deref(), Some(before.as_slice()));
    assert!(!f.out().exists());
    let t = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(t.contains("--rotate") && t.contains("--add"), "{t}");
}

/// Item 5d: with no open key, `--publish` adds the key as today, with or without either option: no key document
/// at all, or one whose only key ended before the new key's `valid_from` (left as it was).
/// Passes today; pinned so the change keeps it.
#[test]
fn p061_5d_no_open_key_publishes_as_today() {
    for (i, opt) in [&[][..], &["--rotate"][..], &["--add"][..]].into_iter().enumerate() {
        // No document.
        let f = Fx::new(&format!("none{i}"), None);
        let o = f.keygen(opt);
        assert!(o.status.success(), "{opt:?}: {}", text(&o));
        let ks = keys(&f.doc().expect("published"));
        assert_eq!(ks, vec![(new_id(&o), FROM.to_string(), None)], "{opt:?}");

        // Only a closed key.
        let old = key_for(H);
        let closed = "2010-01-01T00:00:00.000000Z";
        let f = Fx::new(&format!("closed{i}"), Some(doc_with(&old, Some(closed))));
        let o = f.keygen(opt);
        assert!(o.status.success(), "{opt:?}: {}", text(&o));
        let ks = keys(&f.doc().unwrap());
        assert!(ks.contains(&(old.key_id().to_string(), KEY_FROM.to_string(), Some(closed.to_string()))), "{ks:?}");
        assert!(ks.contains(&(new_id(&o), FROM.to_string(), None)), "{opt:?}: {ks:?}");
        assert_eq!(ks.len(), 2);
    }
}
