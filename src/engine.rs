//! Background worker: owns the adapters, decides when to ask providers, publishes snapshots.
//! It sleeps in one wait call and wakes only for file changes, messages or a due refresh.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};

use crate::choice::{Effective, Model, Pick, Saved, State};
use crate::model::*;
use crate::time::{day_start, now_ms};
use crate::watch::{Changes, Watcher};
use crate::{claude, codex};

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
/// Ask Claude Code what it makes of a change once choosing has paused for this long.
const VERIFY_AFTER: i64 = 600;

pub enum Msg {
    Refresh,
    /// System woke or the network came back.
    Reconnected,
    /// Session locked or display off: stop asking providers until it returns.
    Paused(bool),
    StatusLine(Box<claude::StatusLine>),
    Enabled {
        claude: bool,
        openai: bool,
    },
    Done(Box<Answer>),
    /// The details with the model controls opened or closed.
    Details(bool),
    Choose(Which, Pick),
    Configured(Box<Configured>),
    Quit,
}

/// One account read, with what the tool said about models on the way.
pub struct Answer {
    which: Which,
    started: i64,
    fresh: bool,
    usage: Result<Provider, Status>,
    models: Vec<Model>,
    claude: Option<Effective>,
    codex: Option<codex::Config>,
    /// `config.toml` before the read.
    file: Option<(u64, i64)>,
}

pub struct Configured {
    config: Option<codex::Config>,
    error: Option<String>,
    /// What was to be written, if anything.
    wrote: Option<Saved>,
    file: Option<(u64, i64)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Which {
    Claude,
    Codex,
}

/// When to ask one provider next.
#[derive(Debug, Default)]
struct Poll {
    next: i64,
    fails: u32,
    running: bool,
    enabled: bool,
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
                Status::SignedOut | Status::NotInstalled | Status::NoLimits => IDLE_REFRESH,
                _ => backoff(self.fails),
            };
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
    openai_on: bool,
    codex_efforts: BTreeMap<String, String>,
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
                claude_poll: Poll {
                    enabled: claude_on,
                    ..Default::default()
                },
                codex_poll: Poll {
                    enabled: openai_on,
                    ..Default::default()
                },
                watchers: [None, None, None],
                followed: HashMap::new(),
                next_follow: 0,
                paused: false,
                config_watchers: [None, None],
                config_at: None,
                verify: false,
                claude_written: 0,
                codex: codex::Local::default(),
                codex_job: false,
                codex_want: None,
                codex_reread: false,
                codex_written: 0,
                codex_file: None,
                codex_known: Saved {
                    efforts: codex_efforts,
                    ..Default::default()
                },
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
    /// Claude transcripts, Claude session status, Codex rollouts.
    watchers: [Option<Watcher>; 3],
    /// Logs that grew lately: length and time of the last growth.
    followed: HashMap<PathBuf, (u64, i64)>,
    next_follow: i64,
    paused: bool,
    /// The folders with Claude Code's and Codex's settings, while the model controls are open.
    config_watchers: [Option<Watcher>; 2],
    config_at: Option<i64>,
    /// The next Claude read must ask Claude Code itself.
    verify: bool,
    claude_written: i64,
    codex_job: bool,
    /// The newest choice not yet handed to Codex.
    codex_want: Option<Saved>,
    codex_reread: bool,
    codex_written: i64,
    /// Length and time of `config.toml` when last read.
    codex_file: Option<(u64, i64)>,
    /// Codex's settings as last confirmed, with the remembered effort of every model.
    codex_known: Saved,
    notify: Box<dyn Fn() + Send>,
}

impl Engine {
    fn run(mut self) {
        let mut day = day_start(now_ms());
        self.open_watchers();
        self.scan(day);
        self.read_claude_choice(now_ms());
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
            if self.config_at.is_some_and(|t| now >= t) {
                self.config_at = None;
                self.read_choices(now);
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

            let mut wake = midnight;
            for t in [
                flush_at,
                self.config_at,
                self.next_poll(),
                self.next_follow(),
                self.codex.next_timeout(now),
            ]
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
            let config = handles.len();
            let config_slots: Vec<usize> = (0..2)
                .filter(|i| self.config_watchers[*i].is_some())
                .collect();
            handles.extend(
                config_slots
                    .iter()
                    .map(|i| self.config_watchers[*i].as_ref().unwrap().event),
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
            } else if let Some(&slot) = config_slots.get(index.wrapping_sub(config)) {
                // These folders hold much else that changes while the tools work.
                let hit = match self.config_watchers[slot].as_mut().unwrap().take() {
                    Changes::Files(f) => f.iter().any(|p| {
                        ["settings.json", "config.toml"]
                            .iter()
                            .any(|n| p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(n)))
                    }),
                    Changes::Overflow => true,
                    Changes::Lost => {
                        self.config_watchers[slot] = None;
                        true
                    }
                };
                if hit {
                    self.config_at.get_or_insert(now_ms() + COALESCE_MS);
                }
            } else if let Some(&slot) = slots.get(index.wrapping_sub(1)) {
                match self.watchers[slot].as_mut().unwrap().take() {
                    Changes::Files(f) => changed.extend(f),
                    Changes::Overflow => self.scan(day),
                    Changes::Lost => self.watchers[slot] = None,
                }
                flush_at.get_or_insert(now_ms() + COALESCE_MS);
            } else if self.codex.next_timeout(now).is_some() {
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
                ] {
                    if p.fails > 0 || last.is_none_or(|l| now - l > MANUAL_GAP) {
                        p.next = now;
                    }
                }
                false
            }
            Msg::Reconnected => {
                self.reopen();
                for p in [&mut self.claude_poll, &mut self.codex_poll] {
                    p.fails = 0;
                    p.next = p.next.min(now + 3 * SEC); // Give the network a moment.
                }
                true
            }
            Msg::Paused(p) => {
                self.paused = p;
                false
            }
            Msg::Enabled { claude, openai } => {
                for (p, cur, on) in [
                    (&mut self.claude_poll, &mut self.snap.anthropic, claude),
                    (&mut self.codex_poll, &mut self.snap.openai, openai),
                ] {
                    if on != p.enabled {
                        (p.next, p.fails) = (now, 0);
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
            Msg::Done(a) => {
                self.finished(*a, now);
                true
            }
            Msg::Details(open) => {
                self.config_watchers = if open {
                    [claude::config_dir(), codex::home_dir()].map(|d| Watcher::new(&d, false))
                } else {
                    for c in [&mut self.snap.claude_choice, &mut self.snap.codex_choice] {
                        if c.state == State::Saved || c.saved.is_some() && c.failed() {
                            c.state = State::Ready;
                        }
                        c.undo = c.undo.take().filter(|_| c.state == State::Pending);
                    }
                    [None, None]
                };
                if open {
                    self.read_choices(now);
                }
                true
            }
            Msg::Choose(Which::Claude, pick) => self.choose_claude(&pick, now),
            Msg::Choose(Which::Codex, pick) => self.choose_codex(&pick),
            Msg::Configured(c) => {
                self.configured(*c, now);
                true
            }
            Msg::Quit => false,
        }
    }

    // Models and efforts ------------------------------------------------------------------------

    fn read_choices(&mut self, now: i64) {
        self.read_claude_choice(now);
        let unknown = self.snap.codex_choice.saved.is_none();
        if self.codex_poll.enabled && (unknown || length(&codex_file()) != self.codex_file) {
            self.configure_codex();
        }
    }

    fn read_claude_choice(&mut self, now: i64) {
        let c = &mut self.snap.claude_choice;
        match claude::saved() {
            Ok(s) => {
                if c.read(s) {
                    self.verify_claude(now);
                }
            }
            Err(e) => {
                c.saved = None;
                c.undo = None;
                c.state = State::Failed(e);
            }
        }
    }

    fn verify_claude(&mut self, now: i64) {
        self.verify = true;
        // After failures the next regular read does it.
        self.claude_poll.sooner(now + VERIFY_AFTER);
    }

    fn choose_claude(&mut self, pick: &Pick, now: i64) -> bool {
        self.read_claude_choice(now); // Another program may have changed it a moment ago.
        let c = &mut self.snap.claude_choice;
        let (Some(old), Some(new)) = (c.saved.clone(), c.after(pick)) else {
            return false;
        };
        match claude::save(&old, &new) {
            Ok(now_saved) => {
                c.state = match claude::overriding_variable() {
                    _ if now_saved != new => State::Failed("The settings did not take it".into()),
                    Some(v) => State::Overridden(v.into()),
                    None => State::Saved,
                };
                c.saved = Some(now_saved);
                c.undo = Some(old);
                c.effective = None;
                self.claude_written = now;
                // From the last of several quick choices.
                if self.claude_poll.fails == 0 {
                    self.claude_poll.next = now + VERIFY_AFTER;
                }
                self.verify = true;
            }
            Err(e) => {
                c.saved = claude::saved().ok();
                c.undo = None;
                c.state = State::Failed(e);
            }
        }
        true
    }

    /// Shown at once as pending. Of several quick choices only the newest is written.
    fn choose_codex(&mut self, pick: &Pick) -> bool {
        let c = &mut self.snap.codex_choice;
        let Some(new) = c.after(pick) else {
            return false;
        };
        if c.state != State::Pending {
            c.undo = c.saved.clone();
        }
        c.saved = Some(new.clone());
        c.state = State::Pending;
        self.codex_want = Some(new);
        self.configure_codex();
        true
    }

    /// Run Codex once to write the newest choice, if there is one, and to read its settings.
    fn configure_codex(&mut self) {
        if self.codex_job {
            self.codex_reread = true;
            return;
        }
        self.codex_reread = false;
        let want = self.codex_want.take();
        // The effort belongs to the model being used, chosen or default.
        let set = want.clone().map(|s| {
            let effort = self.codex_key(&s.model).and_then(|k| s.efforts.get(&k));
            (s.model.clone(), effort.cloned())
        });
        let h = self.h.clone();
        self.codex_job = std::thread::Builder::new()
            .stack_size(256 << 10)
            .spawn(move || {
                let before = length(&codex_file());
                let (config, error) = match codex::find_exe() {
                    Some(exe) => codex::configure(&exe, &work_dir(), set),
                    None => (None, Some("Codex was not found".into())),
                };
                let file = if want.is_some() {
                    length(&codex_file())
                } else {
                    before
                };
                h.send(Msg::Configured(Box::new(Configured {
                    config,
                    error,
                    wrote: want,
                    file,
                })));
            })
            .is_ok();
        if !self.codex_job {
            self.snap.codex_choice.state = State::Failed("Codex could not be started".into());
        }
    }

    fn configured(&mut self, r: Configured, now: i64) {
        self.codex_job = false;
        self.codex_file = r.file;
        if r.wrote.is_some() {
            self.codex_written = now;
        }
        if self.codex_want.is_some() {
            return self.configure_codex(); // Superseded while it was being written.
        }
        if let Some(config) = r.config {
            self.take_codex_config(config, r.error, r.wrote);
        } else {
            let c = &mut self.snap.codex_choice;
            c.saved = c.saved.take().map(|_| self.codex_known.clone());
            c.undo = None;
            c.state = State::Failed(r.error.unwrap_or_default());
            self.codex_file = None; // Read again when the details open next.
        }
        if self.codex_reread {
            self.configure_codex();
        }
    }

    fn codex_key(&self, model: &Option<String>) -> Option<String> {
        let default = || {
            let models = &self.snap.codex_choice.models;
            models.iter().find(|m| m.default).map(|m| m.key.clone())
        };
        model.clone().or_else(default)
    }

    fn take_codex_config(
        &mut self,
        config: codex::Config,
        error: Option<String>,
        wrote: Option<Saved>,
    ) {
        // What was just written also carries what is remembered for the other models.
        let mut saved = wrote.clone().unwrap_or_else(|| self.codex_known.clone());
        saved.model = config.model.clone();
        if let Some(key) = self.codex_key(&config.model) {
            match config.effort {
                Some(e) => drop(saved.efforts.insert(key, e)),
                None => drop(saved.efforts.remove(&key)),
            }
        }
        self.codex_known = saved.clone();
        let effective = Effective {
            model: self.codex_key(&config.effective.model),
            ..config.effective
        };
        let c = &mut self.snap.codex_choice;
        if let Some(e) = error {
            (c.saved, c.undo, c.state) = (Some(saved), None, State::Failed(e));
            return;
        }
        match wrote {
            None => drop(c.read(saved)),
            Some(want) => {
                c.state = if saved == want {
                    State::Saved
                } else {
                    State::Failed("Codex kept another value".into())
                };
                c.saved = Some(saved);
            }
        }
        if !c.failed() {
            c.judge(effective);
        }
    }

    /// The part of an account read that concerns models.
    fn take_models(&mut self, a: &mut Answer, now: i64) {
        let models = std::mem::take(&mut a.models);
        let c = match a.which {
            Which::Claude => &mut self.snap.claude_choice,
            Which::Codex => &mut self.snap.codex_choice,
        };
        if !models.is_empty() {
            c.models = models;
        }
        if a.which == Which::Claude {
            // The first figures can come from a record. The models only come from Claude Code.
            self.verify |= !a.fresh && a.usage.is_ok() && c.models.is_empty();
            self.read_claude_choice(now);
            let c = &mut self.snap.claude_choice;
            // An answer from before the last change says nothing about it.
            if let Some(e) = a.claude.take().filter(|_| a.started >= self.claude_written)
                && !c.failed()
            {
                c.judge(e);
                if let Some(v) = claude::overriding_variable() {
                    c.state = State::Overridden(v.into());
                }
            }
        } else if let Some(config) = a.codex.take().filter(|_| {
            !self.codex_job && self.codex_want.is_none() && a.started >= self.codex_written
        }) {
            self.codex_file = a.file;
            self.take_codex_config(config, None, None);
        }
    }

    fn finished(&mut self, mut a: Answer, now: i64) {
        self.reopen();
        self.take_models(&mut a, now);
        let (which, result) = (a.which, a.usage);
        let (poll, cur) = match which {
            Which::Claude => (&mut self.claude_poll, &mut self.snap.anthropic),
            Which::Codex => (&mut self.codex_poll, &mut self.snap.openai),
        };
        poll.running = false;
        let verify = which == Which::Claude && self.verify;
        if !poll.enabled {
            return; // Turned off while the read was under way.
        }
        match result {
            Ok(new) => {
                poll.succeeded(now);
                if just_reset(&new.limits, now) {
                    poll.next = now + MIN;
                }
                cur.set_account(new.account);
                cur.merge(new.limits, true);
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
                if matches!(s, Status::SignedOut | Status::NoLimits) {
                    // Another account's numbers must not linger.
                    *cur = Provider::default();
                }
                cur.unverified_since.get_or_insert(now);
                cur.status = s;
            }
        }
        if verify {
            poll.sooner(now + VERIFY_AFTER); // Changed again during this read.
        }
    }

    fn next_poll(&self) -> Option<i64> {
        if self.paused {
            return None;
        }
        [
            (&self.claude_poll, &self.snap.anthropic),
            (&self.codex_poll, &self.snap.openai),
        ]
        .iter()
        .filter(|(p, _)| p.enabled && !p.running)
        .map(|(p, _)| p.next)
        .min()
    }

    fn poll(&mut self, now: i64) {
        for which in [Which::Claude, Which::Codex] {
            let (p, provider) = match which {
                Which::Claude => (&mut self.claude_poll, &self.snap.anthropic),
                Which::Codex => (&mut self.codex_poll, &self.snap.openai),
            };
            // Ask again just after a window rolls over; its old value no longer applies.
            if let Some(r) = provider.next_reset(now) {
                p.sooner(r * 1000 + 5 * SEC);
            }
            if self.paused || !p.enabled || p.running || now < p.next {
                continue;
            }
            p.running = true;
            p.reads += 1;
            let (h, last) = (self.h.clone(), provider.synced_at.unwrap_or(0));
            let fresh = which == Which::Claude && std::mem::take(&mut self.verify);
            let spawned = std::thread::Builder::new()
                .stack_size(256 << 10)
                .spawn(move || {
                    h.send(Msg::Done(Box::new(read_account(which, last, fresh, now))));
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
        let d = format!(
            "Provider reads since start: Claude {}, Codex {}\nConsecutive failures: Claude {}, Codex {}\n\
             Next read in: Claude {}s, Codex {}s\nUnreadable records skipped: Claude {}, Codex {}\n\
             Folders watched: {} of 3",
            self.claude_poll.reads,
            self.codex_poll.reads,
            self.claude_poll.fails,
            self.codex_poll.fails,
            (self.claude_poll.next - now).max(0) / 1000,
            (self.codex_poll.next - now).max(0) / 1000,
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

fn work_dir() -> PathBuf {
    let cwd = crate::settings::data_dir();
    let _ = std::fs::create_dir_all(&cwd);
    cwd
}

/// `fresh`: ask Claude Code itself, even if its record of the last answer would do.
fn read_account(which: Which, last: i64, fresh: bool, started: i64) -> Answer {
    let (cwd, mut c, mut x) = (
        work_dir(),
        claude::Models::default(),
        codex::Models::default(),
    );
    let file = length(&codex_file());
    let usage = match which {
        Which::Claude => {
            // Another Claude Code process may have asked moments ago; its answer is as good.
            let recent = claude::cached(last.max(now_ms() - MIN)).filter(|_| !fresh);
            match (recent, claude::find_exe()) {
                (Some(p), _) => Ok(p),
                (_, Some(exe)) => claude::query(&exe, &cwd, &mut c, now_ms),
                _ => Err(Status::NotInstalled),
            }
        }
        Which::Codex => match codex::find_exe() {
            Some(exe) => codex::query(&exe, &cwd, &mut x, now_ms),
            None => Err(Status::NotInstalled),
        },
    };
    c.models.append(&mut x.models);
    Answer {
        which,
        started,
        fresh,
        usage,
        models: c.models,
        claude: c.effective,
        codex: x.config,
        file,
    }
}

fn codex_file() -> PathBuf {
    codex::home_dir().join("config.toml")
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
    fn signed_out_waits_for_the_idle_interval() {
        let mut p = Poll::default();
        p.failed(0, &Status::SignedOut);
        assert_eq!(p.next, IDLE_REFRESH);
    }
}
