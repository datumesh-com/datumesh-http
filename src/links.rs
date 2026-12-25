//! What points at a class (16.8, the class layer): `linked_from` of a class answer.
//!
//! The mesh keeps in memory, for each class it has bound, which classes its keys are typed to and its methods
//! return, turned round: from a class to what points at it. A request never reads every class. It reads the
//! store's change marker, which the database moves with every class binding, whatever process writes it
//! ([`crate::marks`], the writers in flight with it), and uses what is in memory when the marker has not moved.
//! When it has, one statement reads the class bindings again ([`Store::class_bindings_from`]), and only the
//! classes of hashes not seen before are read: a class hash means one class for ever. The bindings read include
//! the later ones and the closes, each with its instant, so what is in memory is right at any instant from the
//! read on.

use std::collections::HashMap;
use std::sync::Arc;

use datumesh_core::json::Value;
use datumesh_core::{ClassDescriptor, ClassKey, ErrorCode};

use crate::marks::{tick, Follow};
use crate::mesh::Inner;

/// A key typed to a class, or a method that returns an object of one: keys come before methods.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Member {
    Key,
    Method,
}

/// What a class points at: (the class pointed at, by a key or a method, its name).
type Points = Vec<(String, Member, String)>;

/// A class that points at another from `from` until `until` (the start of its name's next binding).
struct Link {
    class: Arc<str>,
    member: Member,
    name: String,
    from: String,
    until: Option<String>,
}

/// What points at each class, as of any instant from `at` on.
#[derive(Default)]
pub(crate) struct Links {
    at: String,
    by_target: HashMap<String, Vec<Link>>,
    /// What each class points at, by class hash.
    points: HashMap<String, Arc<Points>>,
}

impl Inner {
    /// `linked_from` of the class `name` as of `now`: by class, then keys before methods, then by name. Empty when
    /// nothing points at it.
    pub(crate) fn linked_from(&self, name: &str, now: &str) -> Result<Vec<Value>, ErrorCode> {
        let mut links = self.links.lock().unwrap_or_else(|p| p.into_inner());
        let work = tick(&self.marks.links, &*self.store, Follow::Catalogue);
        // A clock that went back is before what was read.
        if work.is_some() || now < links.at.as_str() {
            let (read, whole) = self.read_links(&links.points, now)?;
            *links = read;
            if let Some(rec) = work.filter(|_| whole) {
                rec.record(&self.marks.links);
            }
        }
        let mut found: Vec<(&str, Member, &str)> = links
            .by_target
            .get(name)
            .into_iter()
            .flatten()
            .filter(|l| l.from.as_str() <= now && l.until.as_deref().is_none_or(|u| now < u))
            .map(|l| (&*l.class, l.member, l.name.as_str()))
            .collect();
        found.sort();
        Ok(found
            .into_iter()
            .map(|(class, member, name)| {
                let kind = match member {
                    Member::Key => "key",
                    Member::Method => "method",
                };
                Value::Object(vec![
                    ("class".into(), Value::String(class.into())),
                    (kind.into(), Value::String(name.into())),
                ])
            })
            .collect())
    }

    /// The links of the classes bound from `now` on; `known` holds what the classes read before point at. False
    /// with them when a class could not be read: it is left out, and the next request reads again.
    fn read_links(&self, known: &HashMap<String, Arc<Points>>, now: &str) -> Result<(Links, bool), ErrorCode> {
        let failed = |e: datumesh_store::Error| {
            tracing::warn!(target: "datumesh_http", error = %e, "linked_from: the class bindings");
            ErrorCode::InputUnavailable
        };
        let rows = self.store.class_bindings_from(now).map_err(failed)?;
        let mut out = Links { at: now.to_string(), ..Links::default() };
        let mut whole = true;
        for (i, (class, from, hash)) in rows.iter().enumerate() {
            let Some(hash) = hash else { continue };
            let points = match known.get(hash).or_else(|| out.points.get(hash)) {
                Some(p) => p.clone(),
                None => match self.points_of(hash) {
                    Ok(p) => Arc::new(p),
                    Err(e) => {
                        tracing::warn!(target: "datumesh_http", class = %class, error = %e, "linked_from: a class is not read");
                        whole = false;
                        continue;
                    }
                },
            };
            out.points.insert(hash.clone(), points.clone());
            let until = rows.get(i + 1).filter(|next| next.0 == *class).map(|next| next.1.clone());
            let class: Arc<str> = class.as_str().into();
            for (target, member, name) in points.iter() {
                out.by_target.entry(target.clone()).or_default().push(Link {
                    class: class.clone(),
                    member: *member,
                    name: name.clone(),
                    from: from.clone(),
                    until: until.clone(),
                });
            }
        }
        Ok((out, whole))
    }

    /// What the class with this hash points at: the classes its keys are typed to, and those its methods return.
    fn points_of(&self, class_hash: &str) -> Result<Points, ErrorCode> {
        let bytes = self.store.class(class_hash).ok().flatten().ok_or(ErrorCode::InputUnavailable)?;
        let d = ClassDescriptor::from_json(&bytes).map_err(|_| ErrorCode::InputUnavailable)?;
        let mut out = Points::new();
        for (k, decl) in &d.keys {
            if let ClassKey::Class(c) = decl {
                out.push((c.clone(), Member::Key, k.clone()));
            }
        }
        for (m, h) in &d.methods {
            let f = self.descriptor(h)?;
            out.extend(f.returns_classes.iter().flatten().map(|c| (c.clone(), Member::Method, m.clone())));
        }
        Ok(out)
    }
}
