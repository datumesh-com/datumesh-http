//! The checks beside a figure (SPEC 16.10, 5.5), as a mesh gives them: the engine walks the figure's way and works its
//! checks out; here is what it cannot know: which checks this reader may receive, and what other meshes say of their
//! cells. Provisional.
//!
//! **The reader.** A check whose cell the configured rules refuse this reader counts as `not_checked` and is not named, so
//! an answer with `checks` is this reader's alone: it is sent `private, no-store`, enters no cache of the mesh, and a job
//! made for another reader is answered without them.
//!
//! **Another mesh.** Its class says whether a function has a check (its bindings, 9.7, and its description, 16.8; kept
//! for as long as a binding is). Where neither it nor
//! anything below it can have one, nothing is asked. Else the topmost cell of that mesh on the way is asked for there, once,
//! with `dm_checks=1`, and what that mesh says is added: what lies below it is that mesh's to say. It is asked as anybody: what it says, it would say to every reader. When
//! it does not say (an earlier revision, not reached, still working it out), its function counts as one `not_checked`.
//! No evaluation of this mesh waits meanwhile.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use datumesh_core::{Cell, Checks, ClassDescriptor};
use datumesh_engine::{ChecksRequest, Elsewhere, Figure};

use crate::apikeys::Principal;
use crate::client::{Client, Fetched};
use crate::config::Rule;
use crate::envelope::Reply;
use crate::foreign::host_of;
use crate::mesh::{Inner, Mesh};

/// How long one question goes on asking other meshes for their checks: the functions of the cells not asked by then count
/// as `not_checked`.
const PATIENCE: Duration = Duration::from_secs(30);

/// The most classes held of other meshes; then it starts afresh.
const CLASSES_HELD: usize = 10_000;

/// Why another mesh's checks are not known. Provisional.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unsaid {
    /// Nothing is said for this cell now.
    Cell,
    /// That mesh says it for no cell now: it is not reached, may not be asked, refuses, or does not know the word.
    Mesh,
}

/// Who is asked for the checks of other meshes' cells: the mesh's own cross-mesh resolver, or what
/// [`MeshBuilder::other_meshes`](crate::MeshBuilder::other_meshes) gives in its place. It must not ask this mesh's engine.
/// Provisional.
pub trait OtherMeshes: Send + Sync {
    /// Whether what stands here may be another mesh's at all. When not, nothing more is asked. Provided: it may.
    fn any(&self) -> bool {
        true
    }

    /// Whether the checks of the cells of the function `fn_name` as of `asof` (now when none) are another mesh's to say:
    /// not when that mesh's class, as bound at that instant, is known to have no check for it, whatever it has now. Asked
    /// once for each function and instant of a question: a figure may read a cell as of an earlier one.
    fn says(&self, fn_name: &str, asof: Option<&str>) -> bool;

    /// Whether the cells of `fn_name` are another mesh's, which is asked for one of them when a check is or may be below it:
    /// what lies there is that mesh's to say.
    fn theirs(&self, fn_name: &str) -> bool;

    /// What that mesh says of `cell` as of `asof` (now when none). Asked at most once for each cell of a question.
    fn checks(&self, cell: &Cell, asof: Option<&str>) -> Result<Checks, Unsaid>;
}

impl Fetched {
    /// What the answer to a question with checks says of them; else whether that mesh may say them for another cell.
    /// Provisional.
    pub fn checks_said(&self) -> Result<Checks, Unsaid> {
        match (&self.answer.checks, self.answer.outcome.as_str()) {
            (Some(said), _) => Ok(said.clone()),
            // An earlier revision refuses the parameter as a name of its own; one that limits its readers refuses the next too.
            (None, "bad_request" | "rate_limited") => Err(Unsaid::Mesh),
            (None, _) => Err(Unsaid::Cell),
        }
    }
}

/// What a mesh said of a name when it was last asked, and when.
#[derive(Clone)]
struct Held {
    /// The class, or that the name is none there; `None` when it is not known.
    class: Option<Option<Arc<ClassDescriptor>>>,
    at: Instant,
}

/// The classes of other meshes, as far as their checks were asked for, each kept for a time. One that could not be had is
/// kept as such for as long. Provisional.
pub struct ClassesThere {
    keep: Duration,
    /// By name and instant (empty: now).
    held: Mutex<HashMap<(String, String), Held>>,
}

impl std::fmt::Debug for ClassesThere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClassesThere").field("keep", &self.keep).finish_non_exhaustive()
    }
}

impl ClassesThere {
    /// None yet; each is kept for `keep`.
    pub fn new(keep: Duration) -> ClassesThere {
        ClassesThere { keep, held: Mutex::new(HashMap::new()) }
    }

    /// Forgets them: each is asked for again.
    pub fn clear(&self) {
        self.held.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }

    /// Whether the class of the function `fn_name`, at its mesh `host` as of `asof` (now when none), has a check for it;
    /// `None` when that is not known. So also when it was another class then, which its mesh does not describe any more:
    /// the cell is then asked for as of that instant, and that mesh says it. A function straight under its host is no
    /// method (2.3), so nothing is asked for it.
    pub fn has_check(&self, client: &Client, host: &str, fn_name: &str, asof: Option<&str>) -> Option<bool> {
        let Some((class, method)) = class_of(fn_name) else { return Some(false) };
        let key = (class.to_string(), asof.unwrap_or_default().to_string());
        let known = self.held.lock().unwrap_or_else(|p| p.into_inner()).get(&key).cloned();
        let found = match known {
            Some(held) if held.at.elapsed() < self.keep => held.class,
            _ => {
                let found = match client.class(host, class, asof) {
                    Ok(c) => Some(c.map(Arc::new)),
                    Err(e) => {
                        tracing::info!(target: "datumesh_http", class, detail = %e.detail, "whether a class of another mesh has checks is not known");
                        None
                    }
                };
                let mut held = self.held.lock().unwrap_or_else(|p| p.into_inner());
                if held.len() >= CLASSES_HELD {
                    held.clear();
                }
                held.insert(key, Held { class: found.clone(), at: Instant::now() });
                found
            }
        };
        found.map(|class| class.is_some_and(|c| c.checked_by.contains_key(method)))
    }
}

/// The class name and the method a function name can be of; none when it stands straight under its host (2.3). Provisional.
pub fn class_of(fn_name: &str) -> Option<(&str, &str)> {
    let (class, method) = fn_name.rsplit_once('/')?;
    datumesh_core::lexical::check_function_name(class, "$").is_ok().then_some((class, method))
}

/// The function a call names.
fn name_of(call: &str) -> &str {
    call.split(['(', '@']).next().unwrap_or(call)
}

/// What another mesh said of a cell as of `at`, for a figure as of `asof`: a check's call says its instant when it is not
/// the figure's (16.10).
fn as_of(said: Checks, at: &str, asof: &str) -> Checks {
    if at == asof {
        return said;
    }
    let mut out = said.clone();
    out.first_not_agreed.clear();
    for call in said.first_not_agreed {
        // Added one by one, which keeps their order.
        let mut one = Checks::default();
        one.first_not_agreed.push(if call.ends_with(')') { format!("{call}?asof={at}") } else { call });
        out.add(one);
    }
    out
}

/// The other meshes for one question.
struct Question<'a> {
    others: &'a dyn OtherMeshes,
    /// Whether the configured rules refuse this reader a function's cells.
    refused: &'a dyn Fn(&str) -> bool,
    /// The figure's instant, and whether it is the question's arrival: that mesh is then asked as of its now, and keeps
    /// what it works out.
    asof: &'a str,
    current: bool,
    /// The figure is a scenario's: another mesh knows nothing of the overrides, so what it would say is of another figure.
    scenario: bool,
    /// The meshes that say nothing.
    silent: RefCell<HashSet<String>>,
    said: RefCell<HashMap<(String, String), Option<Checks>>>,
    until: Instant,
}

impl Question<'_> {
    /// The instant that mesh is asked as of for a cell read as of `at`: none, its now, for one read at the arrival.
    fn instant<'t>(&self, at: &'t str) -> Option<&'t str> {
        (!self.current || at != self.asof).then_some(at)
    }

    fn ask(&self, cell: &Cell, at: &str) -> Option<Checks> {
        let host = host_of(&cell.ns);
        if self.scenario || self.silent.borrow().contains(host) || Instant::now() >= self.until {
            return None;
        }
        let key = (cell.id(), self.instant(at).unwrap_or_default().to_string());
        if let Some(said) = crate::foreign::said_before(&key) {
            return said;
        }
        // This answer is not given: the question is asked again as a whole, and that mesh then.
        if crate::foreign::asks_again() {
            return None;
        }
        let said = match self.others.checks(cell, self.instant(at)) {
            // It names a check that this reader would be refused here: its answer is not passed on.
            Ok(said) if said.first_not_agreed.iter().any(|c| (self.refused)(name_of(c))) => None,
            Ok(said) => Some(as_of(said, at, self.asof)),
            Err(why) => {
                if why == Unsaid::Mesh {
                    self.silent.borrow_mut().insert(host.to_string());
                }
                None
            }
        };
        crate::foreign::keep_said(key, &said);
        said
    }
}

impl Elsewhere for Question<'_> {
    fn says(&self, fn_name: &str, _fn_hash: &str, at: &str) -> bool {
        self.others.says(fn_name, self.instant(at))
    }

    fn theirs(&self, fn_name: &str) -> bool {
        self.others.theirs(fn_name)
    }

    fn checks(&self, cell: &Cell, asof: &str) -> Option<Checks> {
        let key = (cell.id(), asof.to_string());
        if let Some(said) = self.said.borrow().get(&key) {
            return said.clone();
        }
        let said = self.ask(cell, asof);
        self.said.borrow_mut().insert(key, said.clone());
        said
    }
}

impl Inner {
    /// Whether the configured rules refuse `principal` the cells of `fn_name` (`unlicensed`, `payment_required`).
    pub(crate) fn refuses(&self, fn_name: &str, principal: Option<&Principal>) -> bool {
        match self.config.policy.rule(fn_name) {
            None => false,
            Some(Rule::Principals(ps)) => !principal.is_some_and(|p| ps.contains(&p.id)),
            Some(Rule::Price { .. }) => true,
        }
    }

    /// What the checks on the way of `figure` say to `principal` as of `asof`, the instant the figure is of; `current` when
    /// that is the arrival of a question that named none. The figure has a value. What cannot be looked at now, and an
    /// engine that fails, is `unfinished`, never an agreement.
    pub(crate) fn checks_of(
        &self,
        figure: Figure<'_>,
        asof: &str,
        current: bool,
        principal: Option<&Principal>,
    ) -> Checks {
        let refused = |name: &str| self.refuses(name, principal);
        let reader = |cell: &Cell| !refused(&cell.function_name());
        let scenario = matches!(figure, Figure::Scenario(_));
        let question = self.other_meshes().filter(|others| others.any()).map(|others| Question {
            others,
            refused: &refused,
            asof,
            current,
            scenario,
            silent: RefCell::default(),
            said: RefCell::default(),
            until: Instant::now() + PATIENCE,
        });
        let mut ask = ChecksRequest::new(&reader, self.config.checks_max);
        if !scenario {
            ask = if current { ask.arrival(asof) } else { ask.asof(asof) };
        }
        if let Some(q) = &question {
            ask = ask.elsewhere(q);
        }
        let mut attempt = 0;
        loop {
            let said = self.engine.checks_for(figure, &ask);
            // Another mesh's cells that a check read, imported on the way: the engine is told, and looks again.
            let added = self.foreign.take_invalidated();
            for id in &added {
                self.version_added(id);
            }
            if !added.is_empty() && !scenario && attempt < 2 && !crate::foreign::asks_again() {
                attempt += 1;
                continue;
            }
            return said.unwrap_or_else(|e| {
                tracing::info!(target: "datumesh_http", error = %e, "the checks beside a figure");
                let mut nothing = Checks::default();
                nothing.unfinished = true;
                nothing
            });
        }
    }

    /// [`Inner::checks_of`] for the figure at `cell`, which was answered with a value.
    pub(crate) fn checks_at(&self, cell: &Cell, asof: &str, current: bool, principal: Option<&Principal>) -> Checks {
        self.checks_of(Figure::Reads(&[(cell.clone(), None)]), asof, current, principal)
    }

    /// The checks beside the figure of `reply`, the answer to `target` that arrived at `now`; `None` when it has no value.
    /// A `stale` one's are as of its receipt's own instant.
    pub(crate) fn checks_beside(
        &self,
        reply: &Reply,
        target: &crate::call::Target,
        now: &str,
        principal: Option<&Principal>,
    ) -> Option<Checks> {
        match reply.outcome_str()? {
            "ok" => {
                Some(self.checks_at(&target.cell, target.asof().unwrap_or(now), target.asof().is_none(), principal))
            }
            "stale" => {
                let v = datumesh_core::json::parse(&reply.body).ok()?;
                let of = v.get("receipt")?.get("asof")?.as_str()?;
                Some(self.checks_at(&target.cell, of, false, principal))
            }
            _ => None,
        }
    }
}

impl Mesh {
    /// What the checks on the way of `figure` say to `principal` (SPEC 16.10): a cell (`&Cell`), a scenario, or the cells
    /// something read, as of `asof`, the instant the figure is of; `current` when it is the arrival of a question that named
    /// none (a scenario has its own, and neither counts). That the figure has a value is the caller's to know. Blocking.
    /// Provisional.
    pub fn checks<'a>(
        &self,
        figure: impl Into<Figure<'a>>,
        asof: &str,
        current: bool,
        principal: Option<&Principal>,
    ) -> Checks {
        self.inner.checks_of(figure.into(), asof, current, principal)
    }
}
