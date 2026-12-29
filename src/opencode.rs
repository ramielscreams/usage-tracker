//! NVIDIA usage from OpenCode's own database, whichever OpenCode app wrote it. Read-only; only
//! model names, counts, times and status codes are selected, never a message or a credential.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::model::{Fault, Host, ModelUse, Nvidia, Status, Tokens, Use};
use crate::sqlite::{Db, Error, Row};
use crate::time::day_start;

const MIN: i64 = 60_000;
const DAY: i64 = 24 * 60 * MIN;
/// Rows are written when a request starts and completed later, by several programs at once.
const OVERLAP: i64 = 10 * MIN;
/// A request without an end after this long was cut off, for example by a crash.
const ABANDONED: i64 = 6 * 60 * MIN;
/// Silent for this long, a session no longer counts as working.
const QUIET: i64 = 15 * MIN;

fn folder(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| crate::home().join(default))
        .join("opencode")
}

pub fn data_dir() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share")
}

pub fn catalogue_file() -> PathBuf {
    folder("XDG_CACHE_HOME", ".cache").join("models.json")
}

pub fn database() -> PathBuf {
    data_dir().join("opencode.db")
}

pub fn log_file() -> PathBuf {
    data_dir().join("opencode.db-wal")
}

const FIELDS: &str = "m.id, m.session_id, m.time_created, m.time_updated,
 m.data->>'$.tokens.input', m.data->>'$.tokens.output', m.data->>'$.tokens.reasoning',
 m.data->>'$.tokens.cache.read', m.data->>'$.tokens.cache.write', m.data->>'$.cost',
 m.data->>'$.time.completed'";

/// OpenCode 2, and 1.18 and later. The index on `time_created` makes this a short range read.
fn current() -> String {
    format!(
        "SELECT {FIELDS}, m.data->>'$.model.providerID', m.data->>'$.model.id',
 m.data->>'$.error.type', m.data->>'$.error.status', m.data->>'$.error.retryAfterMs',
 m.data->>'$.retry.attempt', m.data->>'$.retry.error.type', m.data->>'$.retry.error.status',
 m.data->>'$.retry.at', m.type, m.data->>'$.status'
 FROM session_message m
 WHERE m.time_created >= ?1 AND m.type IN ('assistant', 'compaction') AND json_valid(m.data)"
    )
}

/// Earlier versions. Their only index starts with the session, so changed sessions come first.
fn legacy() -> String {
    format!(
        "SELECT {FIELDS}, m.data->>'$.providerID', m.data->>'$.modelID',
 m.data->>'$.error.name', m.data->>'$.error.data.statusCode', NULL,
 NULL, NULL, NULL, NULL, 'assistant', NULL
 FROM session s CROSS JOIN message m ON m.session_id = s.id
 WHERE s.time_updated >= ?1 AND m.time_created >= ?1 AND json_valid(m.data)
 AND m.data->>'$.role' = 'assistant'"
    )
}

const BUSY: &str = "SELECT 1 FROM session_v2 WHERE id = ?1 AND time_busy IS NOT NULL
 AND (time_idle IS NULL OR time_busy > time_idle)";

#[derive(Clone, Copy, PartialEq, Debug)]
enum End {
    Open,
    Ok,
    /// Stopped by the user.
    Cancelled,
    Failed(Fault),
}

#[derive(Clone, PartialEq, Debug)]
struct Request {
    at: i64,
    /// Last sign of life: the end, or the last write.
    seen: i64,
    session: u64,
    model: u32,
    end: End,
    limited: u32,
    wait_until: Option<i64>,
    tokens: [u32; 5],
    cost: f32,
}

impl Request {
    fn tokens(&self) -> Tokens {
        let [input, output, reasoning, cache_read, cache_write] = self.tokens.map(u64::from);
        Tokens {
            input,
            output,
            cache_read,
            cache_write,
            reasoning,
        }
    }
}

#[derive(Default)]
struct Session {
    /// Newest request to any provider, and whether that was NVIDIA's API.
    last: i64,
    nvidia: bool,
    key: String,
    busy: Option<bool>,
}

/// The last 30 days of requests.
#[derive(Default)]
pub struct Local {
    requests: HashMap<u64, Request>,
    models: Vec<(Host, String)>,
    /// Finished requests by content. A forked session repeats its parent's rows under new ids.
    finished: HashMap<u64, u64>,
    sessions: HashMap<u64, Session>,
    /// Newest row seen, to continue from.
    newest: i64,
    pub status: Status,
    pub reads: u32,
}

fn hash(v: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

fn fault(kind: &str, status: Option<i64>) -> Fault {
    match (status, kind) {
        (Some(429), _) | (None, "provider.rate-limit") => Fault::RateLimited,
        (Some(402), _) | (None, "provider.quota") => Fault::Quota,
        (Some(401 | 403), _) | (None, "provider.auth" | "ProviderAuthError") => Fault::Refused,
        (Some(404 | 410), _) => Fault::NotAvailable,
        _ => Fault::Other,
    }
}

/// NVIDIA's API, or one of NVIDIA's models on OpenCode's own service. Anything else belongs to
/// another provider, whoever made the model.
fn host(provider: &str, model: &str) -> Option<Host> {
    match provider {
        "nvidia" => Some(Host::Nvidia),
        "opencode" if is_nvidia_made(model) => Some(Host::OpenCode),
        _ => None,
    }
}

pub fn is_nvidia_made(model: &str) -> bool {
    model.contains("nemotron") || model.contains("nvidia")
}

/// Whether the file is in write-ahead mode, by its header. In any other mode a writer leaves no
/// log behind, so its absence says nothing.
fn uses_wal(path: &Path) -> bool {
    let mut head = [0; 20];
    let read = std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head));
    read.is_ok() && head[18] == 2
}

/// First moment of the day `n` days before the one starting at `day`. Safe across clock changes.
fn days_before(day: i64, n: i64) -> i64 {
    day_start(day - n * DAY + 12 * 60 * MIN)
}

impl Local {
    /// Read what is new since the last call. `false` means the database was busy: try again soon.
    pub fn read(&mut self, now: i64) -> bool {
        self.read_file(&database(), now)
    }

    fn read_file(&mut self, path: &Path, now: i64) -> bool {
        if !path.is_file() {
            *self = Self {
                status: Status::NotInstalled,
                ..Default::default()
            };
            return true;
        }
        let oldest = days_before(day_start(now), 29);
        self.forget(oldest);
        self.reads += 1;
        // Without a write-ahead log nobody has the database open. Reading it as immutable then
        // leaves no trace; the second look catches an OpenCode that started meanwhile.
        let wal = PathBuf::from(format!("{}-wal", path.display()));
        let quiet = !wal.exists() && uses_wal(path);
        let position = self.newest;
        let mut r = self.collect(path, quiet, oldest, now);
        if quiet && wal.exists() {
            r = self.collect(path, false, oldest, now);
        }
        if r.is_err() {
            self.newest = position; // Rows may be missing: start from here again.
        }
        match r {
            Ok(()) => self.status = Status::Ok,
            Err(e) if e.is_busy() => return false,
            Err(e) if e.is_schema() => {
                self.status = Status::Failed("This OpenCode version is not supported yet".into())
            }
            Err(e) => {
                crate::debug(format_args!("opencode.db: {e:?}"));
                self.status = Status::Failed("OpenCode's records could not be read".into())
            }
        }
        true
    }

    fn collect(
        &mut self,
        path: &Path,
        immutable: bool,
        oldest: i64,
        now: i64,
    ) -> Result<(), Error> {
        let open = self
            .requests
            .values()
            .filter(|r| r.end == End::Open && now - r.at < ABANDONED)
            .map(|r| r.at)
            .min()
            .unwrap_or(i64::MAX);
        let from = open.min(self.newest - OVERLAP).max(oldest);
        let db = Db::open(path, immutable)?;
        // Newer versions keep the old table after moving its rows, under the same ids.
        let mut old = Err(Error(1));
        if let Ok(mut s) = db.prepare(&legacy()) {
            old = s.each(from, |r| self.row(r));
        }
        match db.prepare(&current()) {
            Ok(mut s) => s.each(from, |r| self.row(r))?,
            Err(e) if e.is_schema() => old?,
            Err(e) => return Err(e),
        }
        let mut busy = db.prepare(BUSY).ok();
        for s in self.sessions.values_mut() {
            s.busy = None;
            if s.nvidia
                && now - s.last < QUIET
                && let Some(q) = &mut busy
            {
                s.busy = q.exists(&s.key).ok();
            }
        }
        Ok(())
    }

    fn forget(&mut self, oldest: i64) {
        let before = self.requests.len();
        self.requests.retain(|_, r| r.at >= oldest);
        if self.requests.len() != before {
            let kept = &self.requests;
            self.finished.retain(|_, id| kept.contains_key(id));
            self.sessions.retain(|_, s| s.last >= oldest);
        }
    }

    fn row(&mut self, r: &Row) {
        let (at, updated) = (r.int(2).unwrap_or(0), r.int(3).unwrap_or(0));
        self.newest = self.newest.max(at);
        let compaction = r.text(20) == "compaction";
        let host = host(r.text(11), r.text(12));
        let session = hash(r.text(1));
        let done = r.int(10);
        let seen = done.unwrap_or(updated).max(at);
        if !compaction {
            let s = self.sessions.entry(session).or_default();
            if seen >= s.last {
                s.last = seen;
                s.nvidia = host == Some(Host::Nvidia);
            }
            if s.key.is_empty() {
                s.key = r.text(1).into();
            }
        }
        let Some(host) = host else { return };

        let kind = r.text(13);
        let end = if compaction {
            // Only finished ones name their model.
            match r.text(21) {
                "completed" => End::Ok,
                _ => return,
            }
        } else if kind.to_ascii_lowercase().contains("abort") {
            End::Cancelled
        } else if !kind.is_empty() {
            End::Failed(fault(kind, r.int(14)))
        } else if done.is_some() {
            End::Ok
        } else {
            End::Open
        };
        let failed = end == End::Failed(Fault::RateLimited);
        let retried = !r.text(17).is_empty() && fault(r.text(17), r.int(18)) == Fault::RateLimited;
        let name = r.text(12);
        let model = self
            .models
            .iter()
            .position(|(h, m)| *h == host && m == name)
            .unwrap_or_else(|| {
                self.models.push((host, name.into()));
                self.models.len() - 1
            }) as u32;
        let count = |i| r.int(i).unwrap_or(0).clamp(0, u32::MAX as i64) as u32;
        let wait = if failed {
            r.int(15).filter(|ms| *ms > 0).map(|ms| seen + ms)
        } else if retried && end == End::Open {
            r.int(19)
        } else {
            None
        };
        let new = Request {
            at,
            seen,
            session,
            model,
            end,
            limited: failed as u32 + if retried { count(16).max(1) } else { 0 },
            wait_until: wait,
            tokens: [4, 5, 6, 7, 8].map(count),
            cost: r.real(9).unwrap_or(0.0) as f32,
        };
        self.put(hash(r.text(0)), new, done);
    }

    fn put(&mut self, id: u64, mut new: Request, done: Option<i64>) {
        if let Some(old) = self.requests.get(&id) {
            // OpenCode can drop the note about a retry once the request succeeded.
            new.limited = new.limited.max(old.limited);
        }
        if new.end != End::Open {
            let content = hash((new.at, done, new.model, new.tokens));
            if *self.finished.entry(content).or_insert(id) != id {
                self.requests.remove(&id);
                return;
            }
        }
        self.requests.insert(id, new);
    }

    /// When the figures next change without a new record.
    pub fn next_change(&self, now: i64) -> Option<i64> {
        let minute = self
            .requests
            .values()
            .flat_map(|r| [r.at + MIN, r.seen + MIN]);
        let quiet = self
            .sessions
            .values()
            .filter(|s| s.nvidia)
            .map(|s| s.last + QUIET);
        minute
            .chain(quiet)
            .filter(|t| *t > now)
            .min()
            .map(|t| t + 1)
    }

    pub fn summary(&self, now: i64) -> Nvidia {
        let day = day_start(now);
        let from = [day, days_before(day, 6), days_before(day, 29)];
        let mut out = Nvidia {
            status: self.status.clone(),
            ..Default::default()
        };
        let mut models: Vec<ModelUse> = self
            .models
            .iter()
            .map(|(host, id)| ModelUse {
                host: *host,
                id: id.clone(),
                ..Default::default()
            })
            .collect();
        let mut starts = vec![];
        // Newest session of the user's own key.
        let mut newest = (0, 0);
        // Ends decide which outcome is the latest, so a slow request is judged when it finishes.
        let mut ends: Vec<(i64, i64)> = vec![(0, 0); models.len()];
        for r in self.requests.values() {
            let (m, end) = (&mut models[r.model as usize], &mut ends[r.model as usize]);
            let own = m.host == Host::Nvidia;
            let one = Use {
                requests: 1,
                ok: (r.end == End::Ok) as u32,
                failed: matches!(r.end, End::Failed(_)) as u32,
                limited: r.limited,
                tokens: r.tokens(),
                cost: r.cost as f64,
            };
            for (i, _) in from.iter().enumerate().filter(|(_, f)| r.at >= **f) {
                m.spans[i].add(&one);
                if own {
                    out.spans[i].add(&one);
                }
            }
            m.last = m.last.max(r.at);
            match r.end {
                End::Ok => {
                    m.last_ok = m.last_ok.max(Some(r.seen));
                    if r.at >= end.1 && r.tokens().total() > 0 {
                        end.1 = r.at;
                        m.context = r.tokens().total();
                    }
                    if r.seen >= end.0 {
                        (end.0, m.fault, m.wait_until) = (r.seen, None, None);
                    }
                }
                End::Failed(f) if r.seen >= end.0 => {
                    (end.0, m.fault, m.wait_until) = (r.seen, Some((r.seen, f)), r.wait_until);
                }
                End::Open if r.wait_until.is_some() => m.wait_until = r.wait_until,
                _ => {}
            }
            if !own {
                continue;
            }
            newest = newest.max((r.at, r.session));
            if r.at >= day {
                out.hours |= 1 << crate::time::local(r.at).wHour.min(23);
                starts.push(r.at);
            }
            out.minute.0 += (now - r.at < MIN) as u32;
            if r.end != End::Open && now - r.seen < MIN {
                out.minute.1 += r.tokens().total();
            }
            out.running += (r.end == End::Open && now - r.seen < QUIET) as u32;
        }
        starts.sort_unstable();
        let mut first = 0;
        for (i, t) in starts.iter().enumerate() {
            while t - starts[first] >= MIN {
                first += 1;
            }
            out.busiest = out.busiest.max((i - first + 1) as u32);
        }
        let open: HashSet<u64> = self
            .requests
            .values()
            .filter(|r| r.end == End::Open)
            .map(|r| r.session)
            .collect();
        for (id, s) in &self.sessions {
            let busy = s.busy.unwrap_or(open.contains(id));
            out.working += (s.nvidia && busy && now - s.last < QUIET) as u32;
        }
        for r in self.requests.values().filter(|r| r.session == newest.1) {
            if models[r.model as usize].host == Host::Nvidia {
                out.session.add(&r.tokens());
            }
        }
        models.retain(|m| m.last > 0);
        models.sort_by_key(|m| std::cmp::Reverse(m.last));
        out.models = models;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlite::testing::Writer;

    const NOW: i64 = 1_798_545_600_000 + 12 * 60 * MIN; // Noon UTC, 29 December 2026.

    struct Fixture {
        dir: PathBuf,
        db: PathBuf,
        w: Writer,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("uw-oc-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let db = dir.join("open code #1.db"); // Characters with a meaning in a URI.
            let w = Writer::new(&db);
            w.run(
                "PRAGMA journal_mode=WAL;
                 CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INT,
                   time_created INT, time_updated INT, data TEXT);
                 CREATE INDEX t ON session_message(time_created);
                 CREATE TABLE session_v2(id TEXT PRIMARY KEY, time_busy INT, time_idle INT);",
            );
            Self { dir, db, w }
        }
        fn put(&self, id: &str, session: &str, at: i64, model: &str, rest: &str) {
            let (provider, model) = model.split_once(':').unwrap();
            self.w.run(&format!(
                "INSERT OR REPLACE INTO session_message VALUES('{id}','{session}','assistant',0,{at},{at},
                 '{{\"model\":{{\"providerID\":\"{provider}\",\"id\":\"{model}\"}},{rest}}}')"
            ));
        }
        fn read(&self, l: &mut Local, now: i64) -> Nvidia {
            assert!(l.read_file(&self.db, now));
            l.summary(now)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn done(at: i64, input: u32, output: u32) -> String {
        format!(
            "\"time\":{{\"created\":{at},\"completed\":{}}},\"cost\":0,\"tokens\":{{\"input\":{input},\"output\":{output},
             \"reasoning\":1,\"cache\":{{\"read\":10,\"write\":0}}}}",
            at + 1000
        )
    }

    const ULTRA: &str = "nvidia:nvidia/ultra";

    #[test]
    fn hosts_are_counted_apart_and_other_providers_not_at_all() {
        let f = Fixture::new("hosts");
        f.put("a", "s", NOW - 5000, ULTRA, &done(NOW - 5000, 100, 20));
        f.put(
            "b",
            "s",
            NOW - 4000,
            "nvidia:qwen/q",
            &done(NOW - 4000, 7, 1),
        );
        f.put(
            "c",
            "s",
            NOW - 3000,
            "opencode:nemotron-free",
            &done(NOW - 3000, 50, 5),
        );
        for other in ["ollama:nemotron", "requesty:nvidia/ultra", "opencode:gpt"] {
            f.put(other, "s", NOW - 2000, other, &done(NOW - 2000, 999, 999));
        }
        let n = f.read(&mut Local::default(), NOW);
        assert_eq!(n.models.len(), 3);
        assert_eq!((n.spans[0].requests, n.spans[0].tokens.input), (2, 107));
        assert_eq!(n.spans[0].tokens.total(), 107 + 21 + 2 + 20);
        assert_eq!(n.current().unwrap().id, "qwen/q");
        assert_eq!(n.models[0].host, Host::OpenCode);
        assert_eq!(n.minute, (2, 150));
        assert_eq!(
            n.session.input, 107,
            "the free model's tokens are not the key's"
        );
    }

    #[test]
    fn an_open_request_is_counted_once_and_completed_later() {
        let f = Fixture::new("open");
        let mut l = Local::default();
        let at = NOW - 30 * MIN;
        f.w.run(&format!("INSERT INTO session_v2 VALUES('s',{NOW},NULL)"));
        f.put(
            "a",
            "s",
            at,
            ULTRA,
            &format!("\"time\":{{\"created\":{at}}}"),
        );
        // A newer finished one must not move the reading position past the open one.
        f.put("b", "s", NOW - 1000, ULTRA, &done(NOW - 1000, 5, 5));
        let n = f.read(&mut l, NOW);
        assert_eq!((n.spans[0].requests, n.spans[0].ok, n.working), (2, 1, 1));
        f.put("a", "s", at, ULTRA, &done(at, 400, 40));
        f.w.run(&format!("UPDATE session_v2 SET time_idle={}", NOW + 1));
        let n = f.read(&mut l, NOW + 10);
        assert_eq!((n.spans[0].requests, n.spans[0].ok, n.working), (2, 2, 0));
        assert_eq!(n.spans[0].tokens.input, 405);
        assert_eq!(f.read(&mut l, NOW + 20), n, "reading again changes nothing");
    }

    #[test]
    fn forks_and_moved_rows_are_not_counted_twice() {
        let f = Fixture::new("fork");
        f.w.run(
            "CREATE TABLE session(id TEXT PRIMARY KEY, time_updated INT);
             CREATE TABLE message(id TEXT PRIMARY KEY, session_id TEXT, time_created INT, time_updated INT, data TEXT);",
        );
        let at = NOW - 5000;
        f.put("a", "s", at, ULTRA, &done(at, 100, 20));
        f.put("fork_1", "s2", at, ULTRA, &done(at, 100, 20));
        // The same row in the old table, and one that exists only there.
        for (id, t, input) in [("a", at, 100), ("old", at - 9000, 30)] {
            f.w.run(&format!(
                "INSERT OR IGNORE INTO session VALUES('s',{NOW});
                 INSERT INTO message VALUES('{id}','s',{t},{t},
                 '{{\"role\":\"assistant\",\"providerID\":\"nvidia\",\"modelID\":\"nvidia/ultra\",{}}}')",
                done(t, input, 20)
            ));
        }
        let mut l = Local::default();
        for _ in 0..2 {
            let u = f.read(&mut l, NOW).spans[0];
            assert_eq!((u.requests, u.tokens.input), (2, 130));
        }
    }

    #[test]
    fn rate_limits_retries_and_refusals() {
        let f = Fixture::new("limits");
        let mut l = Local::default();
        let at = NOW - 5000;
        // Waiting for a repeated try after "too many requests".
        f.put("a", "s", at, ULTRA, &format!(
            "\"time\":{{\"created\":{at}}},\"retry\":{{\"attempt\":2,\"at\":{},\"error\":{{\"type\":\"provider.rate-limit\",\"status\":429}}}}",
            NOW + 30_000
        ));
        let n = f.read(&mut l, NOW);
        assert_eq!(
            (n.spans[0].limited, n.models[0].wait_until),
            (2, Some(NOW + 30_000))
        );
        // It succeeds, and the note about the retry is gone. The events still happened.
        f.put("a", "s", at, ULTRA, &done(at, 10, 1));
        let n = f.read(&mut l, NOW + 100);
        assert_eq!(
            (n.spans[0].limited, n.spans[0].ok, n.models[0].wait_until),
            (2, 1, None)
        );
        // A final refusal with the time the provider asked for.
        let failed = |status: u32, kind: &str| {
            format!(
                "\"time\":{{\"created\":{0},\"completed\":{0}}},\"error\":{{\"type\":\"{kind}\",\"status\":{status},\"retryAfterMs\":60000,\"message\":\"secret\"}}",
                NOW + 200
            )
        };
        f.put(
            "b",
            "s",
            NOW + 200,
            ULTRA,
            &failed(429, "provider.rate-limit"),
        );
        let n = f.read(&mut l, NOW + 300);
        assert_eq!(n.models[0].fault, Some((NOW + 200, Fault::RateLimited)));
        assert_eq!(n.models[0].wait_until, Some(NOW + 60_200));
        assert!(!format!("{n:?}").contains("secret"));
        f.put(
            "c",
            "s",
            NOW + 200,
            "nvidia:gone",
            &failed(404, "provider.invalid-request"),
        );
        f.put(
            "d",
            "s",
            NOW + 200,
            "nvidia:stopped",
            "\"error\":{\"type\":\"aborted\"}",
        );
        let n = f.read(&mut l, NOW + 300);
        let of = |id: &str| n.models.iter().find(|m| m.id == id).unwrap();
        assert_eq!(of("gone").fault.unwrap().1, Fault::NotAvailable);
        assert_eq!(
            (of("stopped").fault, of("stopped").spans[0].failed),
            (None, 0)
        );
        assert_eq!(n.running, 0);
    }

    #[test]
    fn compactions_count_as_requests() {
        let f = Fixture::new("compact");
        f.put(
            "a",
            "s",
            NOW - 5000,
            ULTRA,
            &(done(NOW - 5000, 300, 30) + ",\"status\":\"completed\""),
        );
        f.put("b", "s", NOW - 4000, ULTRA, "\"status\":\"running\"");
        f.w.run("UPDATE session_message SET type='compaction'");
        let u = f.read(&mut Local::default(), NOW).spans[0];
        assert_eq!((u.requests, u.ok, u.tokens.input), (1, 1, 300));
    }

    #[test]
    fn spans_age_and_old_requests_are_forgotten() {
        let f = Fixture::new("spans");
        let mut l = Local::default();
        for (id, days) in [("a", 0), ("b", 3), ("c", 20), ("d", 40)] {
            let at = NOW - days * DAY - 5 * MIN;
            f.put(id, id, at, ULTRA, &done(at, 100, 0));
        }
        let n = f.read(&mut l, NOW);
        assert_eq!(n.spans.map(|u| u.requests), [1, 2, 3]);
        assert_eq!(n.hours.count_ones(), 1);
        let n = f.read(&mut l, NOW + 12 * DAY);
        assert_eq!(n.spans.map(|u| u.requests), [0, 0, 2]);
        assert_eq!((l.requests.len(), l.finished.len()), (2, 2));
    }

    #[test]
    fn busiest_minute_is_a_sliding_window() {
        let f = Fixture::new("busy");
        for (i, s) in [0, 50, 59, 70, 100, 500].iter().enumerate() {
            let at = NOW - 20 * MIN + s * 1000;
            f.put(&i.to_string(), "s", at, ULTRA, &done(at, i as u32, 0));
        }
        let mut l = Local::default();
        let n = f.read(&mut l, NOW);
        assert_eq!((n.busiest, n.minute.0), (4, 0)); // 50, 59, 70 and 100 seconds.
        assert!(l.next_change(NOW).is_none_or(|t| t > NOW));
    }

    #[test]
    fn a_locked_database_is_tried_again_and_a_foreign_one_reported() {
        let f = Fixture::new("lock");
        f.put("a", "s", NOW - 5000, ULTRA, &done(NOW - 5000, 1, 1));
        let mut l = Local::default();
        assert_eq!(f.read(&mut l, NOW).spans[0].requests, 1);
        f.w.run("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; DELETE FROM session_v2");
        let ok = l.read_file(&f.db, NOW);
        let n = l.summary(NOW);
        assert_eq!(
            (n.spans[0].requests, &n.status),
            (1, &Status::Ok),
            "kept while locked: {ok}"
        );
        f.w.run("COMMIT; DROP TABLE session_message; CREATE TABLE session_message(id TEXT); PRAGMA locking_mode=NORMAL; SELECT 1 FROM session_v2;");
        assert!(matches!(f.read(&mut l, NOW).status, Status::Failed(_)));
        f.w.run("INSERT INTO session_message VALUES('x')");
        assert!(l.read_file(&f.dir.join("none.db"), NOW));
        assert_eq!(l.summary(NOW).status, Status::NotInstalled);
    }

    #[test]
    fn a_database_without_a_log_is_read_with_locks() {
        let f = Fixture::new("delete");
        f.put("a", "s", NOW - 5000, ULTRA, &done(NOW - 5000, 1, 1));
        assert!(uses_wal(&f.db));
        f.w.run("PRAGMA journal_mode=DELETE");
        assert!(!uses_wal(&f.db));
        let mut l = Local::default();
        f.w.run("BEGIN EXCLUSIVE");
        assert!(!l.read_file(&f.db, NOW), "locked: try again");
        f.w.run("COMMIT");
        assert_eq!(f.read(&mut l, NOW).spans[0].requests, 1);
    }

    #[test]
    fn reading_leaves_no_trace() {
        let f = Fixture::new("trace");
        f.put("a", "s", NOW - 5000, ULTRA, &done(NOW - 5000, 1, 1));
        let list = |f: &Fixture| {
            let mut v: Vec<(String, Vec<u8>)> = std::fs::read_dir(&f.dir)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| !p.display().to_string().ends_with("-shm"))
                .map(|p| (p.display().to_string(), std::fs::read(p).unwrap()))
                .collect();
            v.sort();
            v
        };
        let before = list(&f);
        assert_eq!(before.len(), 2, "database and log");
        assert_eq!(f.read(&mut Local::default(), NOW).spans[0].requests, 1);
        assert_eq!(list(&f), before);
        // Closed: OpenCode is gone and so are the side files. None may appear.
        let crash = f.dir.join("copy.db");
        std::fs::copy(&f.db, &crash).unwrap();
        std::fs::copy(
            format!("{}-wal", f.db.display()),
            format!("{}-wal", crash.display()),
        )
        .unwrap();
        let mut l = Local::default();
        assert!(l.read_file(&crash, NOW));
        assert_eq!(
            l.summary(NOW).spans[0].requests,
            1,
            "a log left by a crash is read"
        );
        assert_eq!(
            std::fs::read(&crash).unwrap(),
            before[0].1,
            "and not written back"
        );
        let _ = std::fs::remove_file(format!("{}-wal", crash.display()));
        let _ = std::fs::remove_file(format!("{}-shm", crash.display()));
        assert!(l.read_file(&crash, NOW));
        assert!(!Path::new(&format!("{}-wal", crash.display())).exists());
        assert!(!Path::new(&format!("{}-shm", crash.display())).exists());
    }

    /// `cargo test real_records -- --ignored --nocapture`: this PC's own records, counts only.
    #[test]
    #[ignore = "reads the user's OpenCode database"]
    fn real_records() {
        let mut l = Local::default();
        let now = crate::time::now_ms();
        let t = std::time::Instant::now();
        assert!(l.read(now));
        let first = t.elapsed();
        let t = std::time::Instant::now();
        assert!(l.read(now));
        let again = t.elapsed();
        let n = l.summary(now);
        println!("{first:?} first, {again:?} again, {:?}", n.status);
        println!("{:?} {:?}", n.spans[2], n.minute);
        for m in &n.models {
            println!(
                "{:?} {} {:?} {:?}",
                m.host,
                m.id,
                m.spans[2],
                m.fault.map(|f| f.1)
            );
        }
    }
}
