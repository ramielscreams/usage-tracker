//! Background worker: owns the adapters, decides when to ask providers, publishes snapshots.
//! It sleeps in one wait call and wakes only for file changes, messages or a due refresh.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};

use crate::model::*;
use crate::time::{day_start, now_ms};
use crate::watch::{Changes, Watcher};
use crate::{claude, codex, nvidia};

const SEC: i64 = 1000;
const MIN: i64 = 60 * SEC;
/// Collect rapid file events for this long before reading and redrawing.
const COALESCE_MS: i64 = 350;
/// Windows reports an append only once it reaches the folder entry, which can wait until a program
/// that keeps its log open closes it. Logs that grew lately are therefore also checked directly.
const FOLLOW_EVERY: i64 = 800;
const FOLLOW_FOR: i64 = 30 * MIN;
/// Account reads while nothing happens locally: catches use from other devices.
const IDLE_REFRESH: i64 = 15 * MIN;
/// Claude session records carry no percentages, so local work asks for a read this often at most.
const ACTIVE_REFRESH: i64 = 3 * MIN;
/// A manual refresh sooner than this after a successful one is ignored, to respect provider limits.
const MANUAL_GAP: i64 = 10 * SEC;

pub enum Msg {
    Refresh,
    /// System woke or the network came back.
    Reconnected,
    /// Session locked or display off: stop asking providers until it returns.
    Paused(bool),
    StatusLine(Box<claude::StatusLine>),
    Enabled {
        claude: bool,
        codex: bool,
        nvidia: bool,
    },
    /// The NVIDIA API key was replaced or removed.
    NewKey,
    Models(Vec<nvidia::Model>),
    Done(Which, Box<Result<Provider, Status>>),
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Which {
    Claude,
    Codex,
    Nvidia,
}

/// When to ask one provider next.
#[derive(Debug, Default)]
struct Poll {
    next: i64,
    /// The provider asked for no request before this, whoever wants one.
    hold: i64,
    fails: u32,
    running: bool,
    enabled: bool,
    /// The read under way began before the key or the switch changed.
    stale: bool,
    pub reads: u32,
}

impl Poll {
    fn succeeded(&mut self, now: i64) {
        self.fails = 0;
        self.next = now + IDLE_REFRESH;
    }
    fn failed(&mut self, now: i64, status: &Status) {
        self.fails += 1;
        self.next = now
            + match status {
                // Retrying cannot help until the user signs in or installs something.
                Status::SignedOut
                | Status::NotInstalled
                | Status::NoLimits
                | Status::NoKey
                | Status::KeyRefused => IDLE_REFRESH,
                Status::Wait(s) => {
                    self.hold = now + s * SEC;
                    s * SEC
                }
                _ => backoff(self.fails),
            };
    }
    fn due(&self) -> i64 {
        self.next.max(self.hold)
    }
    fn sooner(&mut self, at: i64) {
        // A pending backoff is never shortened by activity.
        if self.fails == 0 {
            self.next = self.next.min(at);
        }
    }
}

/// Actual length and time of the last write, which the folder entry can lag behind.
fn length(p: &Path) -> Option<(u64, i64)> {
    let m = File::open(p).ok()?.metadata().ok()?;
    let at = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH);
    Some((m.len(), at.ok()?.as_millis() as i64))
}

fn follow(followed: &mut HashMap<PathBuf, (u64, i64)>, p: &Path, now: i64) {
    if let Some((len, at)) = length(p).filter(|_| crate::tail::is_log(p))
        && now - at < FOLLOW_FOR
    {
        followed.insert(p.to_owned(), (len, at));
    }
}

/// The answer is from before a reset that has just passed, as Claude Code may repeat its last one
/// for a minute. Limited in time, in case a provider leaves an unused window in the past.
fn just_reset(limits: &[Limit], now: i64) -> bool {
    limits
        .iter()
        .any(|l| l.expired(now) && !l.expired(now - 3 * MIN))
}

fn backoff(fails: u32) -> i64 {
    ((30 * SEC) << fails.saturating_sub(1).min(6)).min(30 * MIN)
}

#[derive(Clone)]
pub struct Handle {
    tx: Sender<Msg>,
    event: usize,
    pub snapshot: Arc<Mutex<Snapshot>>,
    pub diagnostics: Arc<Mutex<String>>,
}

impl Handle {
    pub fn send(&self, m: Msg) {
        if self.tx.send(m).is_ok() {
            unsafe {
                let _ = SetEvent(HANDLE(self.event as _));
            }
        }
    }
    pub fn get(&self) -> Snapshot {
        self.snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

/// `notify` runs on the worker thread each time a new snapshot is ready.
pub fn start(
    initial: Snapshot,
    claude_on: bool,
    codex_on: bool,
    nvidia_on: bool,
    notify: impl Fn() + Send + 'static,
) -> Handle {
    let (tx, rx) = channel();
    let event = unsafe { CreateEventW(None, false, false, None) }.expect("event");
    let h = Handle {
        tx,
        event: event.0 as usize,
        snapshot: Arc::new(Mutex::new(initial.clone())),
        diagnostics: Arc::default(),
    };
    let me = h.clone();
    std::thread::Builder::new()
        .name("engine".into())
        .stack_size(256 << 10)
        .spawn(move || {
            Engine {
                h: me,
                rx,
                snap: initial.clone(),
                claude: claude::Local::default(),
                codex: codex::Local::default(),
                claude_poll: Poll {
                    enabled: claude_on,
                    ..Default::default()
                },
                codex_poll: Poll {
                    enabled: codex_on,
                    ..Default::default()
                },
                watchers: [None, None, None],
                nvidia_poll: Poll {
                    enabled: nvidia_on,
                    ..Default::default()
                },
                followed: HashMap::new(),
                next_follow: 0,
                paused: false,
                notify: Box::new(notify),
            }
            .run()
        })
        .expect("engine thread");
    h
}

struct Engine {
    h: Handle,
    rx: Receiver<Msg>,
    snap: Snapshot,
    claude: claude::Local,
    codex: codex::Local,
    claude_poll: Poll,
    codex_poll: Poll,
    nvidia_poll: Poll,
    /// Claude transcripts, Claude session status, Codex rollouts.
    watchers: [Option<Watcher>; 3],
    /// Logs that grew lately: length and time of the last growth.
    followed: HashMap<PathBuf, (u64, i64)>,
    next_follow: i64,
    paused: bool,
    notify: Box<dyn Fn() + Send>,
}

impl Engine {
    fn run(mut self) {
        // Left by version 1.1.0, which took NVIDIA figures from another program's records.
        let _ = std::fs::remove_file(crate::settings::data_dir().join("nvidia-models.json"));
        let mut day = day_start(now_ms());
        self.open_watchers();
        self.scan(day);
        self.publish();
        let mut changed: HashSet<PathBuf> = HashSet::new();
        let (mut flush_at, mut dirty) = (None::<i64>, false);
        let mut next_open = now_ms() + MIN;
        loop {
            let now = now_ms();
            let midnight = day_start(day + 30 * 60 * MIN);
            if now >= midnight || now < day {
                day = day_start(now);
                self.scan(day);
                dirty = true;
            }
            if flush_at.is_some_and(|t| now >= t) {
                flush_at = None;
                self.read_files(&mut changed, now);
                dirty = true;
            }
            if self.next_follow().is_some_and(|t| now >= t) {
                self.next_follow = now + FOLLOW_EVERY;
                let mut grown = self.grown(now);
                if !grown.is_empty() {
                    self.read_files(&mut grown, now);
                    dirty = true;
                }
            }
            // A tool used for the first time creates its folder only then.
            if self.watchers.iter().any(Option::is_none) && now >= next_open {
                next_open = now + MIN;
                dirty |= self.reopen();
            }
            self.poll(now);
            if std::mem::take(&mut dirty) {
                self.publish();
            }

            // Sessions that count as idle by the clock alone.
            let change = self.codex.next_timeout(now);
            let mut wake = midnight;
            for t in [flush_at, self.next_poll(), self.next_follow(), change]
                .into_iter()
                .flatten()
            {
                wake = wake.min(t);
            }
            if self.snap.claude_code.working > 0 {
                wake = wake.min(now + MIN); // Notice agents that died without updating their record.
                dirty = true;
            }
            if self.watchers.iter().any(Option::is_none) {
                wake = wake.min(next_open);
            }
            let slots: Vec<usize> = (0..3).filter(|i| self.watchers[*i].is_some()).collect();
            let mut handles = vec![HANDLE(self.h.event as _)];
            handles.extend(
                slots
                    .iter()
                    .map(|i| self.watchers[*i].as_ref().unwrap().event),
            );
            let ms = (wake - now_ms()).clamp(0, 3_600_000) as u32;
            let r = unsafe { WaitForMultipleObjects(&handles, false, ms) };
            let index = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            if index == 0 {
                loop {
                    match self.rx.try_recv() {
                        Ok(Msg::Quit) | Err(TryRecvError::Disconnected) => return,
                        Ok(m) => dirty |= self.message(m),
                        Err(TryRecvError::Empty) => break,
                    }
                }
            } else if let Some(&slot) = slots.get(index.wrapping_sub(1)) {
                let got = self.watchers[slot].as_mut().unwrap().take();
                match got {
                    Changes::Files(f) => changed.extend(f),
                    Changes::Overflow => self.scan(day),
                    Changes::Lost => self.watchers[slot] = None,
                }
                flush_at.get_or_insert(now_ms() + COALESCE_MS);
            }
            if change.is_some_and(|t| now_ms() >= t) {
                dirty = true;
            }
        }
    }

    /// Returns whether a folder came (back) under watch, so its files may have changed unseen.
    fn open_watchers(&mut self) -> bool {
        let before = self.watchers.iter().flatten().count();
        let targets = [
            (claude::config_dir().join("projects"), true),
            (claude::config_dir().join("sessions"), false),
            (codex::home_dir().join("sessions"), true),
        ];
        for (slot, (path, recursive)) in self.watchers.iter_mut().zip(targets) {
            if slot.is_none() {
                *slot = Watcher::new(&path, recursive);
            }
        }
        self.watchers.iter().flatten().count() > before
    }

    /// Pick up folders that appeared, or whose watch was lost. Called at least at every refresh.
    fn reopen(&mut self) -> bool {
        let opened = self.open_watchers();
        if opened {
            self.scan(day_start(now_ms()));
        }
        opened
    }

    fn scan(&mut self, day: i64) {
        self.claude.scan(day);
        self.codex.scan(day);
        self.take_codex_limits();
        let now = now_ms();
        for p in self.codex.logs() {
            follow(&mut self.followed, p, now);
        }
    }

    fn next_follow(&self) -> Option<i64> {
        (!self.paused && !self.followed.is_empty()).then_some(self.next_follow)
    }

    /// Followed logs that are longer than when last read. Drops the ones that went quiet.
    fn grown(&mut self, now: i64) -> HashSet<PathBuf> {
        let mut out = HashSet::new();
        self.followed.retain(|p, (len, at)| {
            let new = length(p).map(|(l, _)| l);
            if new.is_some_and(|n| n != *len) {
                out.insert(p.clone());
            }
            new.is_some() && now - *at < FOLLOW_FOR
        });
        out
    }

    fn read_files(&mut self, changed: &mut HashSet<PathBuf>, now: i64) {
        let codex_root = codex::home_dir();
        let mut claude_worked = false;
        for p in changed.drain() {
            follow(&mut self.followed, &p, now);
            if p.starts_with(&codex_root) {
                self.codex.file_changed(&p);
            } else if crate::tail::is_log(&p) {
                self.claude.file_changed(&p);
                claude_worked = true;
            }
        }
        self.take_codex_limits();
        if claude_worked {
            let last = self.snap.anthropic.synced_at.unwrap_or(0);
            self.claude_poll.sooner((last + ACTIVE_REFRESH).max(now));
        }
    }

    fn take_codex_limits(&mut self) {
        let l = std::mem::take(&mut self.codex.limits);
        if self.snap.openai.takes_local() {
            self.snap.openai.merge(l, false);
        }
    }

    /// Returns whether the snapshot may have changed.
    fn message(&mut self, m: Msg) -> bool {
        let now = now_ms();
        match m {
            Msg::Refresh => {
                self.reopen();
                for (p, last) in [
                    (&mut self.claude_poll, self.snap.anthropic.synced_at),
                    (&mut self.codex_poll, self.snap.openai.synced_at),
                    (&mut self.nvidia_poll, self.snap.nvidia.synced_at),
                ] {
                    if p.fails > 0 || last.is_none_or(|l| now - l > MANUAL_GAP) {
                        p.next = now;
                    }
                }
                false
            }
            Msg::Reconnected => {
                self.reopen();
                for p in [
                    &mut self.claude_poll,
                    &mut self.codex_poll,
                    &mut self.nvidia_poll,
                ] {
                    p.fails = 0;
                    p.next = p.next.min(now + 3 * SEC); // Give the network a moment.
                }
                true
            }
            Msg::Paused(p) => {
                self.paused = p;
                false
            }
            Msg::Enabled {
                claude,
                codex,
                nvidia,
            } => {
                for (p, cur, on) in [
                    (&mut self.claude_poll, &mut self.snap.anthropic, claude),
                    (&mut self.codex_poll, &mut self.snap.openai, codex),
                    (&mut self.nvidia_poll, &mut self.snap.nvidia, nvidia),
                ] {
                    if on != p.enabled {
                        (p.next, p.fails, p.stale) = (now, 0, p.running);
                        *cur = Provider {
                            status: if on { Status::Starting } else { Status::Off },
                            ..Default::default()
                        };
                    }
                    p.enabled = on;
                }
                true
            }
            Msg::StatusLine(s) => {
                self.claude.status_line(&s, now);
                let limits = s.limits(now);
                if self.snap.anthropic.takes_local() {
                    self.snap.anthropic.merge(limits, false);
                }
                true
            }
            Msg::Models(m) => {
                self.snap.models = Arc::new(m);
                true
            }
            Msg::NewKey => {
                let p = &mut self.nvidia_poll;
                (p.next, p.hold, p.fails, p.stale) = (now, 0, 0, p.running);
                if self.nvidia_poll.enabled {
                    self.snap.nvidia = Provider::default();
                }
                true
            }
            Msg::Done(which, result) => {
                self.finished(which, *result, now);
                true
            }
            Msg::Quit => false,
        }
    }

    fn finished(&mut self, which: Which, result: Result<Provider, Status>, now: i64) {
        self.reopen();
        let (poll, cur) = match which {
            Which::Claude => (&mut self.claude_poll, &mut self.snap.anthropic),
            Which::Codex => (&mut self.codex_poll, &mut self.snap.openai),
            Which::Nvidia => (&mut self.nvidia_poll, &mut self.snap.nvidia),
        };
        poll.running = false;
        let stale = std::mem::take(&mut poll.stale);
        if !poll.enabled {
            return; // Turned off while the read was under way.
        }
        if stale {
            poll.next = now;
            return;
        }
        match result {
            Ok(new) => {
                poll.succeeded(now);
                if just_reset(&new.limits, now) {
                    poll.next = now + MIN;
                }
                cur.set_account(new.account);
                cur.merge(new.limits, true);
                cur.caps = new.caps;
                cur.extra = new.extra;
                cur.status = Status::Ok;
                cur.unverified_since = None;
                cur.plan = new.plan.or(cur.plan.take());
                cur.split = new.split;
                cur.credits = new.credits;
                cur.account_day = new.account_day;
                cur.synced_at = new.synced_at;
            }
            Err(s) => {
                crate::debug(format_args!("{which:?} read failed: {s:?}"));
                poll.failed(now, &s);
                if matches!(s, Status::SignedOut | Status::NoLimits | Status::NoKey) {
                    // Another account's numbers must not linger.
                    *cur = Provider::default();
                }
                cur.unverified_since.get_or_insert(now);
                cur.status = s;
            }
        }
    }

    fn next_poll(&self) -> Option<i64> {
        if self.paused {
            return None;
        }
        [&self.claude_poll, &self.codex_poll, &self.nvidia_poll]
            .iter()
            .filter(|p| p.enabled && !p.running)
            .map(|p| p.due())
            .min()
    }

    fn poll(&mut self, now: i64) {
        for which in [Which::Claude, Which::Codex, Which::Nvidia] {
            let (p, provider) = match which {
                Which::Claude => (&mut self.claude_poll, &self.snap.anthropic),
                Which::Codex => (&mut self.codex_poll, &self.snap.openai),
                Which::Nvidia => (&mut self.nvidia_poll, &self.snap.nvidia),
            };
            // Ask again just after a window rolls over; its old value no longer applies.
            if let Some(r) = provider.next_reset(now) {
                p.sooner(r * 1000 + 5 * SEC);
            }
            if self.paused || !p.enabled || p.running || now < p.due() {
                continue;
            }
            p.running = true;
            p.reads += 1;
            let (h, last) = (self.h.clone(), provider.synced_at.unwrap_or(0));
            let spawned = std::thread::Builder::new()
                .stack_size(256 << 10)
                .spawn(move || {
                    let r = read_account(which, last, &h);
                    h.send(Msg::Done(which, Box::new(r)));
                });
            if spawned.is_err() {
                p.running = false;
                p.next = now + MIN;
            }
        }
    }

    fn publish(&mut self) {
        let now = now_ms();
        self.snap.claude_code = self.claude.agent();
        self.snap.codex = self.codex.agent(now);
        let mut d = String::new();
        for (name, p) in [
            ("Claude", &self.claude_poll),
            ("Codex", &self.codex_poll),
            ("NVIDIA", &self.nvidia_poll),
        ] {
            d += &format!(
                "{name}: {} reads since start, {} failures in a row, next in {}s\n",
                p.reads,
                p.fails,
                (p.due() - now).max(0) / 1000
            );
        }
        d += &format!(
            "Unreadable records skipped: Claude {}, Codex {}\nFolders watched: {} of 3",
            self.claude.skipped,
            self.codex.skipped,
            self.watchers.iter().flatten().count(),
        );
        *self.h.diagnostics.lock().unwrap_or_else(|e| e.into_inner()) = d;
        let mut shared = self.h.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        if *shared != self.snap {
            *shared = self.snap.clone();
            drop(shared);
            (self.notify)();
        }
    }
}

fn read_account(which: Which, last: i64, h: &Handle) -> Result<Provider, Status> {
    let cwd = crate::settings::data_dir();
    let _ = std::fs::create_dir_all(&cwd);
    match which {
        Which::Claude => {
            // Another Claude Code process may have asked moments ago; its answer is as good.
            if let Some(p) = claude::cached(last.max(now_ms() - MIN)) {
                return Ok(p);
            }
            claude::query(
                &claude::find_exe().ok_or(Status::NotInstalled)?,
                &cwd,
                now_ms,
            )
        }
        Which::Codex => codex::query(
            &codex::find_exe().ok_or(Status::NotInstalled)?,
            &cwd,
            now_ms,
        ),
        Which::Nvidia => {
            let (account, models) = nvidia::query(now_ms);
            if let Some(m) = models {
                h.send(Msg::Models(m));
            }
            account
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_from_before_the_reset_is_asked_again() {
        let l = |resets_at| Limit {
            kind: Kind::Session,
            used: 49.0,
            resets_at,
            source: Source::ClaudeQuery,
            at: 0,
        };
        let now = 1_000 * MIN;
        assert!(just_reset(&[l(Some((now - 5 * SEC) / 1000))], now));
        assert!(!just_reset(
            &[l(Some((now + 5 * SEC) / 1000)), l(None)],
            now
        ));
        assert!(!just_reset(&[l(Some((now - 10 * MIN) / 1000))], now));
    }

    #[test]
    fn backoff_grows_and_is_capped() {
        let v: Vec<i64> = (1..10).map(|f| backoff(f) / SEC).collect();
        assert_eq!(v, [30, 60, 120, 240, 480, 960, 1800, 1800, 1800]);
    }

    #[test]
    fn activity_never_shortens_a_backoff() {
        let mut p = Poll::default();
        p.failed(0, &Status::Failed("x".into()));
        p.sooner(1);
        assert_eq!(p.next, 30 * SEC);
        p.succeeded(100);
        p.sooner(200);
        assert_eq!(p.next, 200);
    }

    #[test]
    fn a_requested_wait_holds_against_everything() {
        let mut p = Poll::default();
        p.failed(0, &Status::Wait(120));
        p.next = 1; // As a manual refresh or a new connection does.
        assert_eq!(p.due(), 120 * SEC);
    }

    #[test]
    fn signed_out_waits_for_the_idle_interval() {
        let mut p = Poll::default();
        p.failed(0, &Status::SignedOut);
        assert_eq!(p.next, IDLE_REFRESH);
    }
}
