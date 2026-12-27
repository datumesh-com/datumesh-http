//! The objects of a class as its `extent.objects_from` lists them (SPEC 16.1, provisional): the keys of the cells, with a value as
//! of the instant, of the stored methods it names; with several methods, each object once. In key order, read a page at a
//! time from the store (`slice_page`), so what is held is one page of each method and never the list. And the cells of a
//! computed method at them ([`ObjectCells`]), for a slice of it.

use std::collections::VecDeque;

use datumesh_core::{Arg, Args, Cell, ErrorCode, Scalar, Slice};
use datumesh_formula::definition::object_list;
use datumesh_formula::ObjectList;
use datumesh_store::Store;

use crate::call::Target;
use crate::computed_slice::{Listed, NoList};
use crate::mesh::Inner;
use crate::publish::Callers;

/// The rows a page of one method has at least and at most: a page of a slice reads about as many as it looks for.
const ROWS: (usize, usize) = (50, 1_000);

/// The cells of one listed method that match, from where the walk is.
struct Method {
    slice: Slice,
    after: Option<Vec<u8>>,
    page: VecDeque<(Vec<u8>, Args)>,
    ended: bool,
}

/// A walk over a class's objects in key order.
pub(crate) struct Objects<'a, S: Store + ?Sized = dyn Store> {
    store: &'a S,
    asof: String,
    rows: usize,
    methods: Vec<Method>,
}

fn failed(e: impl std::fmt::Display) -> ErrorCode {
    tracing::warn!(target: "datumesh_http", error = %e, "the objects of a class");
    ErrorCode::InputUnavailable
}

impl<'a, S: Store + ?Sized> Objects<'a, S> {
    /// The objects with the key arguments `keys` (an open one [`Arg::Slice`]) in the stored functions `functions`
    /// (full name and hash), as of `asof`, reading `rows` of each at a time.
    pub(crate) fn new<'f>(
        store: &'a S,
        functions: impl Iterator<Item = (&'f str, &'f str)>,
        keys: &Args,
        asof: &str,
        rows: usize,
    ) -> Result<Objects<'a, S>, ErrorCode> {
        let mut methods = Vec::new();
        for (name, hash) in functions {
            let (ns, fn_name) = name.rsplit_once('/').ok_or(ErrorCode::InputUnavailable)?;
            let cell = Cell { ns: ns.into(), fn_name: fn_name.into(), fn_hash: hash.into(), args: keys.clone() };
            let slice = Slice::from_value(&cell.to_value()).map_err(failed)?;
            methods.push(Method { slice, after: None, page: VecDeque::new(), ended: false });
        }
        Ok(Objects { store, asof: asof.to_string(), rows, methods })
    }

    /// Goes on after every object with these keys, the first of the class in name order (all of them: one object). An
    /// item of a sort key begins with its type's name, so a byte 0xff is above every item.
    fn after(&mut self, keys: &Args) {
        let parts: Vec<(&str, &str, &str)> =
            keys.iter().filter_map(|(k, a)| a.scalar().map(|v| (k.as_str(), v.ty().as_str(), v.lexical()))).collect();
        let mut key = datumesh_store::sort_key(&parts);
        key.push(0xff);
        for m in &mut self.methods {
            *m = Method { slice: m.slice.clone(), after: Some(key.clone()), page: VecDeque::new(), ended: false };
        }
    }

    /// The next object's keys, bound and open, by name.
    pub(crate) fn next(&mut self) -> Result<Option<Args>, ErrorCode> {
        for m in &mut self.methods {
            if !m.page.is_empty() || m.ended {
                continue;
            }
            let page = self.store.slice_page(&m.slice, &self.asof, m.after.as_deref(), self.rows).map_err(failed)?;
            m.ended = page.len() < self.rows;
            if let Some(last) = page.last() {
                m.after = Some(last.sort_key.clone());
            }
            m.page.extend(page.into_iter().map(|v| (v.sort_key, v.cell.args)));
        }
        let Some(least) = self.methods.iter().filter_map(|m| m.page.front()).map(|(k, _)| k).min().cloned() else {
            return Ok(None);
        };
        let mut found = None;
        for m in &mut self.methods {
            if m.page.front().is_some_and(|(k, _)| *k == least) {
                found = m.page.pop_front().map(|(_, args)| args);
            }
        }
        Ok(found)
    }
}

/// One level of [`ObjectCells`]: open arguments that are next to each other in name order.
enum Level {
    /// Keys of the class.
    Keys(Vec<String>),
    /// Another argument, and the ids its `extent` lists.
    Values(String, Vec<Scalar>),
}

/// Where a level is.
enum Place<'a> {
    /// The object the walk begins at, when there is one, and those after.
    Keys(Option<Args>, Objects<'a>),
    /// The index of the next value.
    Values(usize),
}

/// The cells of a computed method at a class's objects, in key order (15.13: the arguments in ascending name order, the
/// last moving fastest): the open class keys from the objects, any other open argument from its `extent`. Where such an
/// argument stands between two class keys, the objects are walked once for each of its values.
pub(crate) struct ObjectCells<'a> {
    store: &'a (dyn Store + 'static),
    functions: Vec<(String, String)>,
    asof: String,
    rows: usize,
    /// The request's arguments, and those of them that are keys of the class.
    given: Args,
    keys: Args,
    levels: Vec<Level>,
    /// The levels under way, with the values each is at.
    places: Vec<(Place<'a>, Args)>,
    /// The open arguments of the cell to go on after, until the walk is past it.
    cursor: Option<Args>,
}

impl<'a> ObjectCells<'a> {
    /// The next cell's arguments.
    pub(crate) fn next(&mut self) -> Result<Option<Args>, ErrorCode> {
        loop {
            let top = self.places.len();
            if top == 0 {
                return Ok(None);
            }
            let Some(at) = self.step(top - 1)? else {
                self.places.pop();
                self.cursor = None;
                continue;
            };
            if self.cursor.as_ref().is_some_and(|c| at.iter().any(|(k, v)| c.get(k) != Some(v))) {
                self.cursor = None;
            }
            self.places[top - 1].1 = at;
            if top == self.levels.len() {
                let mut args = self.given.clone();
                args.extend(self.places.iter().flat_map(|(_, at)| at.clone()));
                return Ok(Some(args));
            }
            self.enter()?;
        }
    }

    /// The next values of the open level `i`.
    fn step(&mut self, i: usize) -> Result<Option<Args>, ErrorCode> {
        match (&self.levels[i], &mut self.places[i].0) {
            (Level::Values(name, values), Place::Values(at)) => {
                let v = values.get(*at).cloned();
                *at += 1;
                Ok(v.map(|v| Args::from([(name.clone(), Arg::Value(v))])))
            }
            (Level::Keys(names), Place::Keys(first, objects)) => {
                let object = match first.take() {
                    Some(o) => o,
                    None => match objects.next()? {
                        Some(o) => o,
                        None => return Ok(None),
                    },
                };
                // Of the objects with the same keys up to here, one: the next is after them all.
                if self.levels[i + 1..].iter().any(|l| matches!(l, Level::Keys(_))) {
                    objects.after(&up_to(&object, names));
                }
                Ok(Some(object.into_iter().filter(|(k, _)| names.contains(k)).collect()))
            }
            _ => Err(ErrorCode::InputUnavailable),
        }
    }

    /// Opens the next level, at the cursor's values while the walk is at the cursor: the last level after them, another
    /// at the first not before them.
    fn enter(&mut self) -> Result<(), ErrorCode> {
        let i = self.places.len();
        let last = i + 1 == self.levels.len();
        let Some(level) = self.levels.get(i) else { return Ok(()) };
        let place = match level {
            Level::Values(name, values) => {
                let from = self.cursor.as_ref().and_then(|c| c.get(name)).and_then(Arg::scalar).map_or(0, |v| {
                    values.partition_point(|x| {
                        let o = datumesh_formula::eval::cmp_scalar(x, v);
                        o == std::cmp::Ordering::Less || (last && o == std::cmp::Ordering::Equal)
                    })
                });
                Place::Values(from)
            }
            Level::Keys(names) => {
                let mut keys = self.keys.clone();
                for (_, at) in &self.places {
                    keys.extend(
                        at.iter().filter(|(k, _)| self.keys.contains_key(*k)).map(|(k, v)| (k.clone(), v.clone())),
                    );
                }
                // One object is enough of a level with class keys after it, and of the one the cursor is at.
                let inner = self.levels[i + 1..].iter().any(|l| matches!(l, Level::Keys(_)));
                let mut objects = self.objects(&keys, if inner { 1 } else { self.rows })?;
                let mut first = None;
                if let Some(c) = &self.cursor {
                    keys.extend(names.iter().filter_map(|k| Some((k.clone(), c.get(k)?.clone()))));
                    if !last {
                        first = self.there(&keys)?;
                    }
                    objects.after(&up_to(&keys, names));
                }
                Place::Keys(first, objects)
            }
        };
        self.places.push((place, Args::new()));
        Ok(())
    }

    /// The first object with these keys, some open or none. With none open they name one cell of each listed method,
    /// which no slice object can (4.4): its version as of the instant.
    fn there(&self, keys: &Args) -> Result<Option<Args>, ErrorCode> {
        if keys.values().any(|a| matches!(a, Arg::Slice)) {
            return self.objects(keys, 1)?.next();
        }
        for (name, hash) in &self.functions {
            let (ns, fn_name) = name.rsplit_once('/').ok_or(ErrorCode::InputUnavailable)?;
            let cell = Cell { ns: ns.into(), fn_name: fn_name.into(), fn_hash: hash.clone(), args: keys.clone() };
            if self.store.version_asof(&cell.id(), &self.asof).map_err(failed)?.is_some_and(|v| !v.withdrawn) {
                return Ok(Some(keys.clone()));
            }
        }
        Ok(None)
    }

    fn objects(&self, keys: &Args, rows: usize) -> Result<Objects<'a>, ErrorCode> {
        Objects::new(self.store, self.functions.iter().map(|(n, h)| (n.as_str(), h.as_str())), keys, &self.asof, rows)
    }
}

/// The keys of `keys` up to the last of `names`, in name order.
fn up_to(keys: &Args, names: &[String]) -> Args {
    keys.iter().filter(|(k, _)| names.last().is_some_and(|n| *k <= n)).map(|(k, v)| (k.clone(), v.clone())).collect()
}

impl Inner {
    /// The cells of `target`, a slice of a computed method `N/m` as of `asof`, after the cell with the open arguments
    /// `cursor`: where `N` is a class with `extent.objects_from` then, `m` its method (the same function) that takes all its
    /// keys, and a key with no `extent` is open. `arg` is an open argument with no `extent`, which the refusal names
    /// when this is not so; an open argument beside the keys needs an `extent` too. About `rows` objects are read at a time.
    pub(crate) fn object_cells(
        &self,
        target: &Target,
        listed: &Listed,
        arg: String,
        asof: &str,
        cursor: Option<Args>,
        rows: usize,
    ) -> Result<ObjectCells<'_>, NoList> {
        let list = object_list(&target.cell.ns, &Callers::of_store(&*self.store), asof)
            .map_err(|e| NoList::Failed(failed(e)))?;
        let d = &target.bound.descriptor;
        let of_class = |l: &ObjectList| {
            d.order.as_ref().is_some_and(|o| o.starts_with(&l.keys))
                && l.methods.get(&target.cell.fn_name) == Some(&target.cell.fn_hash)
        };
        let Some(list) = list.filter(of_class) else { return Err(NoList::NoIds(arg)) };
        let mut levels: Vec<Level> = Vec::new();
        for (k, _) in target.cell.args.iter().filter(|(_, a)| matches!(a, Arg::Slice)) {
            match levels.last_mut() {
                _ if !list.keys.contains(k) => levels.push(Level::Values(k.clone(), listed.ids(k)?)),
                Some(Level::Keys(names)) => names.push(k.clone()),
                _ => levels.push(Level::Keys(vec![k.clone()])),
            }
        }
        let keys = target.cell.args.iter().filter(|(k, _)| list.keys.contains(k)).map(|(k, a)| (k.clone(), a.clone()));
        let mut cells = ObjectCells {
            store: &*self.store,
            functions: list.functions().map(|(n, h)| (n.to_string(), h.to_string())).collect(),
            asof: asof.to_string(),
            rows: rows.clamp(ROWS.0, ROWS.1),
            keys: keys.collect(),
            given: target.cell.args.clone(),
            levels,
            places: Vec::new(),
            cursor,
        };
        cells.enter().map_err(NoList::Failed)?;
        Ok(cells)
    }
}
