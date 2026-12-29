//! Jobs (SPEC 5.5): requests answered `pending`, held in memory.
//!
//! A job id is 32 random bytes from the operating system's CSPRNG, as 64 lowercase hex
//! digits (256 bits). A completed job's result is kept at least the configured TTL (300 s or
//! more) after it is first served, and the same after completion when it is never served;
//! then it is forgotten, and its id is unknown (`E_JOB_UNKNOWN`). A job's result is the
//! envelope its `/cell` request would have had, bound to the original request.
//!
//! Since http 0.6.1 (CONTRACT-patch-0.6.1 item 4) the table is also indexed by request (cell
//! id, asof, pin and whether it asks for the checks): a request matching a job is answered from it. The index holds at most
//! one entry per job held and is pruned with the table.
//!
//! Jobs live in the process: a restart forgets them, and a client then gets `E_JOB_UNKNOWN`
//! and sends the original request again, which the store (and, once warm, the memo) answers
//! at once, since the evaluation's receipt was stored when it completed.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use datumesh_core::Request;

use crate::envelope::Reply;

struct Job {
    request: Request,
    /// Who asked, for an answer that depends on it: the checks beside a figure (16.10).
    reader: Option<String>,
    created: Instant,
    result: Option<Reply>,
    completed: Option<Instant>,
    first_served: Option<Instant>,
}

/// What a poll finds.
pub(crate) enum Poll {
    /// Still running: the original request and the seconds it has run.
    Running(Request, u64),
    /// Done: its envelope, and whether all of it is for the one who polls: the checks in it (16.10) were worked out for the
    /// reader who asked.
    Done(Reply, bool),
    /// Unknown or expired.
    Unknown,
}

/// What a request matching a job is answered with (4a).
pub(crate) enum Reuse {
    /// The job still runs: its id, its request and the seconds it has run.
    Running(String, Request, u64),
    /// The job is done: its envelope, as a poll answers it.
    Done(Reply),
}

/// The job table and its request index, under one lock.
#[derive(Default)]
struct Table {
    jobs: HashMap<String, Job>,
    /// The job holding each request. An entry names a job in `jobs`; a job need not have one.
    by_request: HashMap<Request, String>,
}

impl Table {
    /// Forgets job `id`, and its request entry when that entry names it.
    fn remove(&mut self, id: &str) {
        if let Some(j) = self.jobs.remove(id) {
            if self.by_request.get(&j.request).is_some_and(|x| x == id) {
                self.by_request.remove(&j.request);
            }
        }
    }
}

pub(crate) struct Jobs {
    map: Mutex<Table>,
    ttl: Duration,
    max: usize,
    /// Mean duration of completed jobs, in milliseconds (an exponential moving average).
    ewma_ms: AtomicU64,
    pub(crate) created: AtomicU64,
    pub(crate) completed: AtomicU64,
    /// Requests answered from a running job (`datumesh_jobs_reused_total{state="running"}`).
    pub(crate) reused_running: AtomicU64,
    /// Requests answered from a done job (`datumesh_jobs_reused_total{state="done"}`).
    pub(crate) reused_done: AtomicU64,
}

impl Jobs {
    pub(crate) fn new(ttl: Duration, max: usize) -> Jobs {
        Jobs {
            map: Mutex::new(Table::default()),
            ttl,
            max,
            ewma_ms: AtomicU64::new(1000),
            created: AtomicU64::new(0),
            completed: AtomicU64::new(0),
            reused_running: AtomicU64::new(0),
            reused_done: AtomicU64::new(0),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Table> {
        self.map.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn expired(&self, j: &Job, now: Instant) -> bool {
        match (j.first_served, j.completed) {
            (Some(s), _) => now.duration_since(s) > self.ttl,
            (None, Some(c)) => now.duration_since(c) > self.ttl,
            (None, None) => false,
        }
    }

    /// Forgets every expired job.
    fn prune(&self, t: &mut Table, now: Instant) {
        let gone: Vec<String> = t.jobs.iter().filter(|(_, j)| self.expired(j, now)).map(|(id, _)| id.clone()).collect();
        for id in gone {
            t.remove(&id);
        }
    }

    /// A new job for `request` of `reader` ([`crate::mesh::Inner::reader_of`]); `None` when the table is full (of running
    /// jobs).
    pub(crate) fn create(&self, request: Request, reader: Option<String>) -> Option<String> {
        let mut b = [0u8; 32];
        getrandom::fill(&mut b).ok()?;
        let id = datumesh_core::lexical::to_hex(&b);
        let now = Instant::now();
        let mut t = self.lock();
        if t.jobs.len() >= self.max {
            self.prune(&mut t, now);
            if t.jobs.len() >= self.max {
                return None;
            }
        }
        t.by_request.insert(request.clone(), id.clone());
        let job = Job { request, reader, created: now, result: None, completed: None, first_served: None };
        t.jobs.insert(id.clone(), job);
        self.created.fetch_add(1, Ordering::Relaxed);
        Some(id)
    }

    /// Records a job's result. A `pending` is none: it would be handed out as the answer until the job is forgotten, so
    /// an error that may pass is recorded in its place.
    pub(crate) fn complete(&self, id: &str, reply: Reply) {
        let reply = if reply.status == 202 {
            crate::envelope::error_reply(datumesh_core::ErrorCode::EvalUnavailable)
        } else {
            reply
        };
        let now = Instant::now();
        let mut t = self.lock();
        if let Some(j) = t.jobs.get_mut(id) {
            let ms = now.duration_since(j.created).as_millis() as u64;
            let old = self.ewma_ms.load(Ordering::Relaxed);
            self.ewma_ms.store((old * 3 + ms) / 4, Ordering::Relaxed);
            j.result = Some(reply);
            j.completed = Some(now);
            self.completed.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// The estimate for a job that has run `elapsed` seconds.
    pub(crate) fn estimate(&self, elapsed: u64) -> u64 {
        let mean = self.ewma_ms.load(Ordering::Relaxed).div_ceil(1000);
        mean.saturating_sub(elapsed).max(1)
    }

    /// The job a request matching `request` is answered from (4a): a running job for any
    /// request; a done job only when the request names an asof (`named_asof`), and then
    /// counting as served (its TTL starts now, if it has not started). One that asks for the checks
    /// (16.10) matches only a job of the same `reader`. `None`: evaluate.
    pub(crate) fn reuse(&self, request: &Request, named_asof: bool, reader: Option<&str>) -> Option<Reuse> {
        let now = Instant::now();
        let mut t = self.lock();
        let id = t.by_request.get(request)?.clone();
        let j = t.jobs.get_mut(&id)?;
        if self.expired(j, now) {
            t.remove(&id);
            return None;
        }
        if request.checks() && j.reader.as_deref() != reader {
            return None;
        }
        match &j.result {
            None => {
                self.reused_running.fetch_add(1, Ordering::Relaxed);
                let elapsed = now.duration_since(j.created).as_secs();
                Some(Reuse::Running(id, request.clone(), elapsed))
            }
            Some(r) if named_asof => {
                j.first_served.get_or_insert(now);
                self.reused_done.fetch_add(1, Ordering::Relaxed);
                Some(Reuse::Done(r.clone()))
            }
            Some(_) => None,
        }
    }

    /// A poll of `id` by `reader`.
    pub(crate) fn poll(&self, id: &str, reader: Option<&str>) -> Poll {
        let now = Instant::now();
        let mut t = self.lock();
        let Some(j) = t.jobs.get_mut(id) else { return Poll::Unknown };
        if self.expired(j, now) {
            t.remove(id);
            return Poll::Unknown;
        }
        match &j.result {
            Some(r) => {
                j.first_served.get_or_insert(now);
                Poll::Done(r.clone(), !j.request.checks() || j.reader.as_deref() == reader)
            }
            None => Poll::Running(j.request.clone(), now.duration_since(j.created).as_secs()),
        }
    }

    /// A poll that does not count as serving the result.
    pub(crate) fn poll_peek(&self, id: &str) -> Poll {
        let t = self.lock();
        match t.jobs.get(id) {
            None => Poll::Unknown,
            Some(j) => match &j.result {
                Some(r) => Poll::Done(r.clone(), false),
                None => Poll::Running(j.request.clone(), j.created.elapsed().as_secs()),
            },
        }
    }

    /// Jobs held, and those still running.
    pub(crate) fn counts(&self) -> (usize, usize) {
        let t = self.lock();
        (t.jobs.len(), t.jobs.values().filter(|j| j.result.is_none()).count())
    }
}
