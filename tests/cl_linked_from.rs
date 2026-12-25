//! The class layer (PLAN-class-layer piece 2): `describe` of a class carries `linked_from`, the mesh's own statement of
//! which classes it holds point at this one. Each entry is `{"class", "key"}` (a key of that class typed to this class:
//! `{"class": <this>}` in the class's keys) or `{"class", "method"}` (a method of that class whose `returns` has this class
//! in `classes`), in a stable order. It covers the classes this mesh has bound now; a class held but not bound is not
//! listed, and a class defined again is read as it is now. It is outside every hash: the class hash and the descriptor
//! member of the answer are what they were without it. A class that nothing points at has no `linked_from` (absent, as
//! `describe` leaves out `extensions`, `description` and every other empty member: checked in cr_extends.rs and classes_describe.rs).
//!
//! The name `linked_from`, and the entry members `class`, `key` and `method`, are provisional (the plan's draft text).
//! The order I test is ascending by `class` and, within one class, by the key or method name; the plan says only "stable".
//! How the answer says the statement is the mesh's own is not fixed by the plan: this file tests that it is a member of the
//! answer beside `descriptor`, not inside it, and nothing about a marker.
//!
//! The world is `bank`: `account` (key `number`; methods `caption` returning a `caption`, `merged_into` returning an
//! `account`), `caption` (key `code`), `row` (keys `account` typed to account, and `n`), `transfer` (keys `from` and `to`,
//! both typed to account), `tag` (key `caption` typed to caption), `memo` (a method `about` returning an `account` or a
//! `caption`) and `lonely` (nothing points at it).

mod common;
#[path = "common/crworld.rs"]
mod crworld;

use common::lite::*;
use common::pub031::{class_line, descriptor_hash, descriptor_line, function_line, stored_descriptor, BEFORE, T2};
use common::readpath::*;
use common::world::{call_path, class_json};
use crworld::*;
use datumesh_store::Store;
use serde_json::{json, Value};

fn name(n: &str) -> String {
    format!("{HOST}/bank/{n}")
}

const PLAIN: &str = r#"{"key_normalisation":"none","type":"string"}"#;
const ARG: &str = r#"{"type":"string","valid":false}"#;

fn typed_key(class: &str) -> String {
    format!(r#"{{"class":"{class}"}}"#)
}

/// An argument that holds the key of an object of `class` (7, 16.5).
fn typed_arg(class: &str) -> String {
    format!(r#"{{"classes":["{class}"],"type":"string","valid":false}}"#)
}

fn returns_class(classes: &[String]) -> String {
    let c: Vec<String> = classes.iter().map(|c| format!("\"{c}\"")).collect();
    format!(r#"{{"classes":[{}],"type":"string"}}"#, c.join(","))
}

fn sig(args: &[(&str, String)], returns: &str) -> String {
    let a: Vec<String> = args.iter().map(|(k, v)| format!("\"{k}\":{v}")).collect();
    let o: Vec<String> = args.iter().map(|(k, _)| format!("\"{k}\"")).collect();
    format!(r#"{{"args":{{{}}},"order":[{}],"returns":{returns}}}"#, a.join(","), o.join(","))
}

/// A method: its name, its arguments with their declarations, what it returns.
type Method = (&'static str, Vec<(&'static str, String)>, String);

/// A class of the world: its short name, its keys (`(key, class descriptor member, function argument)`) and its methods
/// (`(method, extra arguments after the keys, returns)`). A method takes the class's keys first, in order.
struct Class {
    short: &'static str,
    keys: Vec<(&'static str, String, String)>,
    methods: Vec<Method>,
}

impl Class {
    fn full(&self) -> String {
        name(self.short)
    }

    fn method_sig(&self, extra: &[(&str, String)], returns: &str) -> String {
        let mut args: Vec<(&str, String)> = self.keys.iter().map(|(k, _, a)| (*k, a.clone())).collect();
        args.extend(extra.iter().map(|(k, a)| (*k, a.clone())));
        sig(&args, returns)
    }

    /// The function lines of the class's methods (bound at [`BEFORE`]).
    fn function_lines(&self) -> Vec<String> {
        self.methods
            .iter()
            .map(|(m, extra, returns)| {
                function_line(&format!("{}/{m}", self.full()), &self.method_sig(extra, returns), None)
            })
            .collect()
    }

    /// The class line, once the methods' functions are bound.
    fn class_line(&self, lite: &Lite, bound: Option<&str>) -> String {
        let keys: Vec<String> = self.keys.iter().map(|(k, d, _)| format!("\"{k}\":{d}")).collect();
        let order: Vec<&str> = self.keys.iter().map(|(k, _, _)| *k).collect();
        let methods: Vec<(&str, String)> =
            self.methods.iter().map(|(m, _, _)| (*m, fn_hash(lite, &format!("{}/{m}", self.full())))).collect();
        let m: Vec<(&str, &str)> = methods.iter().map(|(a, b)| (*a, b.as_str())).collect();
        class_line(&self.full(), &class_json(&format!("{{{}}}", keys.join(",")), &order, &m, HOST, ""), bound)
    }
}

fn plain_key(k: &'static str) -> (&'static str, String, String) {
    (k, PLAIN.to_string(), ARG.to_string())
}

fn key_typed_to(k: &'static str, class: &str) -> (&'static str, String, String) {
    (k, typed_key(class), typed_arg(class))
}

fn number() -> String {
    r#"{"type":"number","unit":"1"}"#.to_string()
}

fn account() -> Class {
    Class {
        short: "account",
        keys: vec![plain_key("number")],
        methods: vec![
            ("balance", vec![], number()),
            ("caption", vec![], returns_class(&[name("caption")])),
            ("merged_into", vec![], returns_class(&[name("account")])),
        ],
    }
}
fn caption() -> Class {
    Class { short: "caption", keys: vec![plain_key("code")], methods: vec![("title", vec![], "\"string\"".into())] }
}
fn row() -> Class {
    Class {
        short: "row",
        keys: vec![key_typed_to("account", &name("account")), plain_key("n")],
        methods: vec![("amount", vec![], number())],
    }
}
fn transfer() -> Class {
    Class {
        short: "transfer",
        keys: vec![key_typed_to("from", &name("account")), key_typed_to("to", &name("account"))],
        methods: vec![("amount", vec![], number())],
    }
}
fn tag() -> Class {
    Class {
        short: "tag",
        keys: vec![key_typed_to("caption", &name("caption"))],
        methods: vec![("note", vec![], "\"string\"".into())],
    }
}
fn memo() -> Class {
    Class {
        short: "memo",
        keys: vec![plain_key("id")],
        methods: vec![("about", vec![], returns_class(&[name("account"), name("caption")]))],
    }
}
fn lonely() -> Class {
    Class { short: "lonely", keys: vec![plain_key("id")], methods: vec![("weight", vec![], number())] }
}

/// The classes of the world, in the order they are published (a class typed to another comes after it).
fn world() -> Vec<Class> {
    vec![caption(), account(), row(), transfer(), tag(), memo(), lonely()]
}

/// Publishes the functions of `classes` at [`BEFORE`], then their class lines at [`NOW`].
fn publish_classes(lite: &Lite, classes: &[Class], bound: Option<&str>) {
    let fns: Vec<String> = classes.iter().flat_map(Class::function_lines).collect();
    publish(lite, "functions.jsonl", &fns, BEFORE).unwrap_or_else(|e| panic!("functions: {e}"));
    let lines: Vec<String> = classes.iter().map(|c| c.class_line(lite, bound)).collect();
    publish(lite, "classes.jsonl", &lines, NOW).unwrap_or_else(|e| panic!("classes: {e}"));
}

async fn served(label: &str, classes: &[Class]) -> Served {
    let lite = Lite::new(label);
    publish_classes(&lite, classes, None);
    build_served(lite, None, |_| {}).await
}

fn describe_path(id: &str) -> String {
    format!("/describe/{}", call_path(id))
}

/// `linked_from` of the class `short`, as `(class, "key" or "method", name)`; the answer must be a class answer, and every
/// entry exactly two members (`class` and one of `key`, `method`). `None` when the member is absent.
async fn links(m: &Served, short: &str) -> Option<Vec<(String, String, String)>> {
    let a = ask(m, &describe_path(&name(short))).await;
    assert_eq!((a.status, a.kind()), (200, Some("class")), "{}", a.text);
    let list = a.v.get("linked_from")?;
    let list = list.as_array().unwrap_or_else(|| panic!("linked_from is an array: {}", a.text));
    Some(
        list.iter()
            .map(|e| {
                let o = e.as_object().unwrap_or_else(|| panic!("an entry is an object: {}", a.text));
                assert_eq!(o.len(), 2, "an entry has `class` and one of `key`, `method`: {e}");
                let class = o["class"].as_str().unwrap_or_else(|| panic!("class is a string: {e}")).to_string();
                let (kind, member) = match (o.get("key"), o.get("method")) {
                    (Some(k), None) => ("key", k),
                    (None, Some(m)) => ("method", m),
                    _ => panic!("exactly one of key and method: {e}"),
                };
                (class, kind.to_string(), member.as_str().unwrap_or_else(|| panic!("a name: {e}")).to_string())
            })
            .collect(),
    )
}

fn link(short: &str, kind: &str, member: &str) -> (String, String, String) {
    (name(short), kind.to_string(), member.to_string())
}

// ---------------------------------------------------------------------------------------------------------------------

/// Rows typed to an account by key: `row` has a key `account` of the class `account`, and `transfer` two. The account's
/// describe lists them, each key on its own, with the methods that return an account (here `merged_into`, its own, and `memo`'s
/// `about`), in the order of the class names and, within one class, of the member names.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rows_typed_to_an_account_by_key_are_listed() {
    let m = served("cl-lf-keys", &world()).await;
    assert_eq!(
        links(&m, "account").await,
        Some(vec![
            link("account", "method", "merged_into"),
            link("memo", "method", "about"),
            link("row", "key", "account"),
            link("transfer", "key", "from"),
            link("transfer", "key", "to"),
        ])
    );
}

/// An account whose recorded method returns a caption: the class `account`'s method `caption` is listed on `caption`'s
/// describe, with the methods of other classes that return a caption and the key of `tag` typed to it. Recorded cells
/// of the method change nothing: the statement is about the classes, not the objects.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_whose_method_returns_a_caption_is_listed_on_the_caption() {
    let lite = Lite::new("cl-lf-method");
    publish_classes(&lite, &world(), None);
    let cell = cell_line(
        &format!("{}/caption", name("account")),
        &[("number", "string", "A1")],
        ("string", &format!(r#"{}(code:"ASSET")"#, name("caption"))),
    );
    publish(&lite, "cells.jsonl", &[cell], T2).unwrap_or_else(|e| panic!("cell: {e}"));
    let m = build_served(lite, None, |_| {}).await;
    let expected = Some(vec![
        link("account", "method", "caption"),
        link("memo", "method", "about"),
        link("tag", "key", "caption"),
    ]);
    assert_eq!(links(&m, "caption").await, expected);
    // The method is what is listed, not the objects it returns for: the cell is there, the answer is the same.
    let object = ask(&m, &describe_path(&format!(r#"{}(number:"A1")"#, name("account")))).await;
    assert_eq!((object.status, object.kind()), (200, Some("object")), "{}", object.text);
    assert!(object.v.get("linked_from").is_none(), "linked_from is a member of a class answer: {}", object.text);
}

/// A class that nothing points at has no `linked_from`: the member is absent (not an empty array), and the answer has the
/// members it had before (`class`, `class_hash`, `descriptor`, `kind`, `methods`, `publisher`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_class_nothing_points_at_has_no_linked_from() {
    let m = served("cl-lf-none", &world()).await;
    assert_eq!(links(&m, "lonely").await, None);
    let a = ask(&m, &describe_path(&name("lonely"))).await;
    let mut keys: Vec<&str> = a.v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, ["class", "class_hash", "descriptor", "kind", "methods", "publisher"], "{}", a.text);
    // `row` is pointed at by nothing either: it is a source of links only. And `tag`, which only points.
    assert_eq!(links(&m, "row").await, None);
    assert_eq!(links(&m, "tag").await, None);
    // A mesh with one class only.
    let m = served("cl-lf-one", &[lonely()]).await;
    assert_eq!(links(&m, "lonely").await, None);
}

/// Outside every hash: `class_hash` is the hash of the class as bound, and `descriptor` the descriptor held by the store,
/// with and without `linked_from` (a class that is pointed at, and the same class on a mesh where nothing points at it).
/// `linked_from` is a member of the answer beside `descriptor`, never inside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn linked_from_is_outside_every_hash() {
    let with = served("cl-lf-hash-with", &world()).await;
    let without = served("cl-lf-hash-without", &[account()]).await;
    let a = ask(&with, &describe_path(&name("account"))).await;
    let b = ask(&without, &describe_path(&name("account"))).await;
    assert!(a.v.get("linked_from").is_some(), "{}", a.text);
    // The only class of the second mesh that could point at the account is the account itself.
    assert_eq!(links(&without, "account").await, Some(vec![link("account", "method", "merged_into")]));
    assert_eq!(a.v["class_hash"], b.v["class_hash"], "the same class, the same hash");
    assert_eq!(a.v["descriptor"], b.v["descriptor"]);
    assert_eq!(a.v["methods"], b.v["methods"]);
    assert_eq!(a.v["class_hash"].as_str(), Some(class_hash(&with.lite, &name("account")).as_str()));
    let bytes = with.lite.store.class(&class_hash(&with.lite, &name("account"))).unwrap().unwrap();
    assert_eq!(
        serde_json::to_vec(&a.v["descriptor"]).unwrap(),
        serde_json::to_vec(&serde_json::from_slice::<Value>(&bytes).unwrap()).unwrap()
    );
    // Not inside the descriptor, and not in the methods.
    assert!(a.v["descriptor"].get("linked_from").is_none(), "{}", a.text);
    assert!(a.v["methods"].as_object().unwrap().values().all(|x| x.get("linked_from").is_none()), "{}", a.text);
}

/// A class defined again so that the old version no longer points: `row` is bound again at T2 with a plain key `account`
/// (the old class is still held, by its hash), and the account's describe no longer lists `row`. A class defined again to
/// point at the account is listed from then on, while the account's own class hash and descriptor stay as they were.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_class_defined_again_is_read_as_it_is_now() {
    let lite = Lite::new("cl-lf-again");
    publish_classes(&lite, &world(), None);
    let account_hash = class_hash(&lite, &name("account"));
    let old_row = class_hash(&lite, &name("row"));
    let old_lonely = class_hash(&lite, &name("lonely"));
    // `row` again: its key `account` is a plain string now. `lonely` again: its key `id` is typed to the account.
    let row2 = stored_descriptor(&sig(&[("account", ARG.to_string()), ("n", ARG.to_string())], &number()));
    let lonely2 = stored_descriptor(&sig(&[("id", typed_arg(&name("account")))], &number()));
    let row_class = class_json(
        &format!(r#"{{"account":{PLAIN},"n":{PLAIN}}}"#),
        &["account", "n"],
        &[("amount", &descriptor_hash(&row2))],
        HOST,
        "",
    );
    let lonely_class = class_json(
        &format!(r#"{{"id":{}}}"#, typed_key(&name("account"))),
        &["id"],
        &[("weight", &descriptor_hash(&lonely2))],
        HOST,
        "",
    );
    publish(
        &lite,
        "again.jsonl",
        &[
            descriptor_line(&row2),
            descriptor_line(&lonely2),
            class_line(&name("row"), &row_class, None),
            class_line(&name("lonely"), &lonely_class, None),
        ],
        T2,
    )
    .unwrap_or_else(|e| panic!("again: {e}"));
    assert_ne!(class_hash(&lite, &name("row")), old_row);
    assert_ne!(class_hash(&lite, &name("lonely")), old_lonely);
    let m = build_served(lite, None, |_| {}).await;
    assert_eq!(
        links(&m, "account").await,
        Some(vec![
            link("account", "method", "merged_into"),
            link("lonely", "key", "id"),
            link("memo", "method", "about"),
            link("transfer", "key", "from"),
            link("transfer", "key", "to"),
        ]),
        "row is gone, lonely is there"
    );
    // The account itself is the class it was.
    let a = ask(&m, &describe_path(&name("account"))).await;
    assert_eq!(a.v["class_hash"].as_str(), Some(account_hash.as_str()));
    assert_eq!(class_hash(&m.lite, &name("account")), account_hash);
    // And `lonely` is pointed at by nothing, as before.
    assert_eq!(links(&m, "lonely").await, None);
}

/// A class held but not bound is not listed: a class closed at T2 (held by its hash, bound to no name now), and a class
/// whose binding starts later than the mesh's now. Neither points at the account as far as describe goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_class_held_but_not_bound_is_not_listed() {
    let lite = Lite::new("cl-lf-held");
    let (not_yet, future) = (
        Class {
            short: "later",
            keys: vec![key_typed_to("account", &name("account"))],
            methods: vec![("amount", vec![], number())],
        },
        "2027-01-01T00:00:00.000000Z",
    );
    publish_classes(&lite, &world(), None);
    // The class of a binding that has not begun: its function, then its class line bound from the future.
    publish(&lite, "later-functions.jsonl", &not_yet.function_lines(), T2)
        .unwrap_or_else(|e| panic!("later functions: {e}"));
    publish(&lite, "later.jsonl", &[not_yet.class_line(&lite, Some(future))], "2026-11-15T12:00:03.000000Z")
        .unwrap_or_else(|e| panic!("later class: {e}"));
    // `row` is closed: held by hash, bound to nothing now.
    let row_hash = class_hash(&lite, &name("row"));
    publish(&lite, "close.jsonl", &[json!({"close": name("row")}).to_string()], "2026-11-15T12:00:04.000000Z")
        .unwrap_or_else(|e| panic!("close: {e}"));
    assert!(lite.store.class(&row_hash).unwrap().is_some(), "the closed class is still held");
    let m = build_served(lite, None, |_| {}).await;
    assert_eq!(
        links(&m, "account").await,
        Some(vec![
            link("account", "method", "merged_into"),
            link("memo", "method", "about"),
            link("transfer", "key", "from"),
            link("transfer", "key", "to"),
        ])
    );
}

/// The order is stable: ascending by class name, then by the key or method name, whatever the order the classes were
/// published in; the same mesh built twice, in two orders, gives the same list byte for byte, and asking twice gives the
/// same bytes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_order_is_stable() {
    let forward = served("cl-lf-order-a", &world()).await;
    let mut reversed = world();
    // Reversed, except that a class typed to another still comes after it.
    reversed.reverse();
    reversed.sort_by_key(|c| match c.short {
        "caption" => 0,
        "account" => 1,
        _ => 2,
    });
    let backward = served("cl-lf-order-b", &reversed).await;
    let (a, b) = (links(&forward, "account").await.unwrap(), links(&backward, "account").await.unwrap());
    assert_eq!(a, b);
    let mut sorted = a.clone();
    sorted.sort();
    assert_eq!(a, sorted, "ascending by class, then by member name");
    // Bytes: the member of the answer is the same text on both meshes and on a second ask.
    let one = ask(&forward, &describe_path(&name("account"))).await;
    let two = ask(&forward, &describe_path(&name("account"))).await;
    let three = ask(&backward, &describe_path(&name("account"))).await;
    assert_eq!(
        serde_json::to_string(&one.v["linked_from"]).unwrap(),
        serde_json::to_string(&two.v["linked_from"]).unwrap()
    );
    assert_eq!(
        serde_json::to_string(&one.v["linked_from"]).unwrap(),
        serde_json::to_string(&three.v["linked_from"]).unwrap()
    );
    // The caption's list too: a class that is in the list through a key and one through a method.
    assert_eq!(links(&forward, "caption").await, links(&backward, "caption").await);
}
