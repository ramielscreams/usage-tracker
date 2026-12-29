//! Normalised usage model. Every value keeps where it came from and when the provider reported it.

use serde::{Deserialize, Serialize};

/// Values older than this are drawn as stale. Longer than the idle refresh interval.
pub const STALE_MS: i64 = 20 * 60_000;
/// Two reset timestamps closer than this describe the same window.
const SAME_WINDOW_S: i64 = 120;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Source {
    ClaudeQuery,
    ClaudeCache,
    ClaudeStatusLine,
    ClaudeTranscript,
    CodexQuery,
    CodexRollout,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Confidence {
    /// Account-wide value reported by the provider.
    Provider,
    /// Exact counts from records on this PC only.
    LocalRecords,
}

impl Source {
    pub fn confidence(self) -> Confidence {
        match self {
            Source::ClaudeTranscript => Confidence::LocalRecords,
            _ => Confidence::Provider,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Source::ClaudeQuery => "Claude Code usage query",
            Source::ClaudeCache => "Claude Code usage cache",
            Source::ClaudeStatusLine => "Claude Code status line",
            Source::ClaudeTranscript => "Claude Code session records",
            Source::CodexQuery => "Codex app-server",
            Source::CodexRollout => "Codex session records",
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Kind {
    Session,
    Weekly,
    /// Model- or feature-specific allowance, named by the provider.
    Scoped(String),
    /// A window of a length this version does not know, in minutes.
    Other(i64),
}

impl Kind {
    pub fn from_minutes(mins: Option<i64>, fallback: Kind) -> Kind {
        match mins {
            Some(300) => Kind::Session,
            Some(10080) => Kind::Weekly,
            Some(m) => Kind::Other(m),
            None => fallback,
        }
    }
    pub fn label(&self) -> String {
        match self {
            Kind::Session => "Session".into(),
            Kind::Weekly => "Weekly".into(),
            Kind::Scoped(s) => s.clone(),
            Kind::Other(m) if m % 1440 == 0 => format!("{}-day", m / 1440),
            Kind::Other(m) if m % 60 == 0 => format!("{}-hour", m / 60),
            Kind::Other(m) => format!("{m}-minute"),
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Limit {
    pub kind: Kind,
    /// Percent consumed, as reported.
    pub used: f32,
    /// Unix seconds.
    pub resets_at: Option<i64>,
    pub source: Source,
    /// When the provider reported it, Unix ms.
    pub at: i64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Freshness {
    Live,
    Stale,
    /// The window rolled over after this value was reported, so the value no longer applies.
    Expired,
}

impl Limit {
    pub fn expired(&self, now_ms: i64) -> bool {
        self.resets_at.is_some_and(|r| r * 1000 <= now_ms)
    }
    /// Percent left, or `None` once the window has rolled over.
    pub fn remaining(&self, now_ms: i64) -> Option<f32> {
        (!self.expired(now_ms)).then(|| (100.0 - self.used).clamp(0.0, 100.0))
    }
}

impl Provider {
    /// How far a limit can be trusted now. Age alone is not enough: a value from before a failed
    /// read, a restart or a new sign-in is unverified however recent it is.
    pub fn freshness(&self, l: &Limit, now_ms: i64) -> Freshness {
        if l.expired(now_ms) {
            Freshness::Expired
        } else if now_ms - l.at > STALE_MS || self.unverified_since.is_some_and(|t| l.at < t) {
            Freshness::Stale
        } else {
            Freshness::Live
        }
    }
}

/// Decide whether `new` replaces `cur` for the same allowance.
pub fn supersedes(cur: &Limit, new: &Limit) -> bool {
    // A direct answer from the provider is authoritative, whatever it says.
    if matches!(
        new.source,
        Source::ClaudeQuery | Source::ClaudeCache | Source::CodexQuery
    ) {
        return new.at >= cur.at;
    }
    // Records are read out of order after a rescan; an older one never wins.
    if new.at < cur.at || new.expired(new.at) {
        return false;
    }
    let same = match (cur.resets_at, new.resets_at) {
        (Some(c), Some(n)) => (c - n).abs() <= SAME_WINDOW_S,
        (c, n) => c == n,
    };
    match (new.source, same) {
        // An idle terminal re-sends the figure from its own last response with no timestamp. Within
        // a window only a higher value is known to be newer, and another window only counts once
        // the current one is over or was never started.
        (Source::ClaudeStatusLine, true) => new.used > cur.used,
        (Source::ClaudeStatusLine, false) => cur.resets_at.is_none() || cur.expired(new.at),
        _ => true,
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Starting,
    Ok,
    /// Turned off by the user.
    Off,
    NotInstalled,
    SignedOut,
    /// The account has no subscription windows, for example API-key sign-in.
    NoLimits,
    Failed(String),
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Provider {
    pub status: Status,
    /// Set while the newest account read has not succeeded: values from before this are unverified.
    pub unverified_since: Option<i64>,
    pub plan: Option<String>,
    pub account: Option<String>,
    pub limits: Vec<Limit>,
    /// Provider-reported share of the weekly allowance by product, percent of the limit.
    pub split: Vec<(String, f32)>,
    /// Extra usage or credit balance, only when the provider reports one.
    pub credits: Option<String>,
    /// Account-wide tokens for the newest day the provider reports: (date, tokens).
    pub account_day: Option<(String, u64)>,
    /// Last successful account-wide read, Unix ms.
    pub synced_at: Option<i64>,
}

impl Provider {
    #[cfg(test)]
    pub fn limit(&self, kind: &Kind) -> Option<&Limit> {
        self.limits.iter().find(|l| &l.kind == kind)
    }

    /// Merge limits. `complete` means the provider sent the full set, so missing ones are gone.
    /// Returns whether anything visible changed.
    pub fn merge(&mut self, new: Vec<Limit>, complete: bool) -> bool {
        let before = self.limits.clone();
        if complete {
            let newest = new.iter().map(|n| n.at).max().unwrap_or(i64::MAX);
            self.limits
                .retain(|c| c.at > newest || new.iter().any(|n| n.kind == c.kind));
        }
        for n in new {
            match self.limits.iter_mut().find(|c| c.kind == n.kind) {
                Some(c) if supersedes(c, &n) => *c = n,
                Some(_) => {}
                None => self.limits.push(n),
            }
        }
        self.limits.sort_by_key(|l| match &l.kind {
            Kind::Session => (0, 0),
            Kind::Other(m) => (1, *m),
            Kind::Weekly => (2, 0),
            Kind::Scoped(_) => (3, 0),
        });
        self.limits != before
    }

    /// Whether local records may speak for this account at the moment.
    pub fn takes_local(&self) -> bool {
        !matches!(
            self.status,
            Status::Off | Status::SignedOut | Status::NoLimits
        )
    }

    /// Switch account: nothing from the previous one may stay on screen.
    pub fn set_account(&mut self, account: Option<String>) {
        if account.is_some() && self.account.is_some() && account != self.account {
            *self = Provider::default();
        }
        if account.is_some() {
            self.account = account;
        }
    }

    pub fn next_reset(&self, now_ms: i64) -> Option<i64> {
        self.limits
            .iter()
            .filter_map(|l| l.resets_at)
            .filter(|r| r * 1000 > now_ms)
            .min()
    }
}

/// Token counts with one meaning for both providers: `input` excludes cached tokens.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// Only where it is counted apart from `output`, as OpenCode does.
    pub reasoning: u64,
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write + self.reasoning
    }
    pub fn add(&mut self, o: &Tokens) {
        self.input += o.input;
        self.output += o.output;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
        self.reasoning += o.reasoning;
    }
    pub fn sub(&mut self, o: &Tokens) {
        self.input = self.input.saturating_sub(o.input);
        self.output = self.output.saturating_sub(o.output);
        self.cache_read = self.cache_read.saturating_sub(o.cache_read);
        self.cache_write = self.cache_write.saturating_sub(o.cache_write);
        self.reasoning = self.reasoning.saturating_sub(o.reasoning);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Context {
    pub tokens: u64,
    /// `None` when no source reports the window size.
    pub window: Option<u64>,
}

/// What one local agent (Claude Code or Codex) is doing on this PC.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Agent {
    /// Session records could be read. Without that, token counts are unknown, not zero.
    pub known: bool,
    /// Sessions working right now.
    pub working: u32,
    pub model: Option<String>,
    pub session: Tokens,
    pub today: Tokens,
    pub context: Option<Context>,
    /// Session cost, only when the tool itself reports it (Claude Code status line).
    pub cost_usd: Option<f64>,
    pub last_activity: Option<i64>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Snapshot {
    pub anthropic: Provider,
    pub openai: Provider,
    pub claude_code: Agent,
    pub codex: Agent,
    pub nvidia: Nvidia,
}

/// Who runs the model. The same model on two hosts has two separate limits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Host {
    /// NVIDIA's API, with the user's own key.
    #[default]
    Nvidia,
    /// NVIDIA models that OpenCode offers itself. No NVIDIA key is involved.
    OpenCode,
}

/// Why a request failed, as far as its status code tells.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    RateLimited,
    /// Credits or quota used up (402).
    Quota,
    /// The key was not accepted (401, 403).
    Refused,
    /// This account cannot call the model, or it is gone (404, 410).
    NotAvailable,
    Other,
}

impl Fault {
    pub fn label(self) -> &'static str {
        match self {
            Fault::RateLimited => "Rate limited",
            Fault::Quota => "Quota used up",
            Fault::Refused => "Key refused",
            Fault::NotAvailable => "Not available",
            Fault::Other => "Failed",
        }
    }
}

/// Requests and tokens over some time, counted from OpenCode's records on this PC.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Use {
    pub requests: u32,
    pub ok: u32,
    pub failed: u32,
    /// Answers "too many requests", including those a repeated try got past.
    pub limited: u32,
    pub tokens: Tokens,
    /// As recorded by OpenCode, in US dollars.
    pub cost: f64,
}

impl Use {
    pub fn add(&mut self, o: &Use) {
        self.requests += o.requests;
        self.ok += o.ok;
        self.failed += o.failed;
        self.limited += o.limited;
        self.tokens.add(&o.tokens);
        self.cost += o.cost;
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct ModelUse {
    pub host: Host,
    pub id: String,
    /// Today, 7 days and 30 days, each including today.
    pub spans: [Use; 3],
    pub last: i64,
    pub last_ok: Option<i64>,
    /// Set while the newest finished request is a failed one.
    pub fault: Option<(i64, Fault)>,
    /// The provider asked to wait until then.
    pub wait_until: Option<i64>,
    /// Size of the newest answered conversation, in tokens.
    pub context: u64,
}

/// NVIDIA has no allowance that can be read, so this holds counts and never a percentage.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Nvidia {
    pub status: Status,
    /// NVIDIA's API only. Today, 7 days, 30 days.
    pub spans: [Use; 3],
    /// Bit per hour of today with at least one request.
    pub hours: u32,
    /// Requests started and tokens finished within the last 60 seconds.
    pub minute: (u32, u64),
    /// Most requests started within any 60 seconds of today.
    pub busiest: u32,
    pub working: u32,
    pub running: u32,
    pub session: Tokens,
    /// Newest first, both hosts.
    pub models: Vec<ModelUse>,
    pub catalogue: std::sync::Arc<crate::nvidia::Catalogue>,
}

impl Nvidia {
    /// The model in use, or used last. The user's own key comes first.
    pub fn current(&self) -> Option<&ModelUse> {
        self.models
            .iter()
            .find(|m| m.host == Host::Nvidia)
            .or(self.models.first())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lim(used: f32, resets: i64, source: Source, at: i64) -> Limit {
        Limit {
            kind: Kind::Session,
            used,
            resets_at: Some(resets),
            source,
            at,
        }
    }

    #[test]
    fn idle_terminal_cannot_lower_a_newer_value() {
        let cur = lim(40.0, 10_000, Source::ClaudeQuery, 5_000);
        assert!(!supersedes(
            &cur,
            &lim(20.0, 10_000, Source::ClaudeStatusLine, 9_000)
        ));
        assert!(supersedes(
            &cur,
            &lim(41.0, 10_030, Source::ClaudeStatusLine, 9_000)
        ));
    }

    #[test]
    fn another_window_counts_only_when_the_current_one_is_over() {
        let cur = lim(90.0, 10_000, Source::ClaudeQuery, 5_000);
        // Two unexpired windows cannot both be this account's: the terminal belongs to another one.
        assert!(!supersedes(
            &cur,
            &lim(1.0, 28_000, Source::ClaudeStatusLine, 9_000)
        ));
        assert!(supersedes(
            &cur,
            &lim(1.0, 28_000, Source::ClaudeStatusLine, 10_000_000)
        ));
        assert!(
            !supersedes(&cur, &lim(99.0, 1_000, Source::ClaudeStatusLine, 2_000_000)),
            "already expired"
        );
        let idle = Limit {
            resets_at: None,
            ..lim(0.0, 0, Source::ClaudeQuery, 5_000)
        };
        assert!(supersedes(
            &idle,
            &lim(1.0, 28_000, Source::ClaudeStatusLine, 9_000)
        ));
        assert!(!supersedes(
            &idle,
            &lim(80.0, 7, Source::ClaudeStatusLine, 9_000)
        ));
    }

    #[test]
    fn older_rollout_record_never_overwrites_account_read() {
        let cur = lim(24.0, 10_000, Source::CodexQuery, 5_000);
        assert!(!supersedes(
            &cur,
            &lim(14.0, 10_000, Source::CodexRollout, 4_000)
        ));
        assert!(
            !supersedes(&cur, &lim(14.0, 99_000, Source::CodexRollout, 4_000)),
            "older, whatever its window"
        );
        // Provider-side correction or an early reset may lower the value.
        assert!(supersedes(
            &cur,
            &lim(3.0, 10_000, Source::CodexRollout, 6_000)
        ));
    }

    #[test]
    fn expired_window_has_no_remaining_value() {
        let l = lim(80.0, 10, Source::ClaudeQuery, 9_000);
        assert_eq!(l.remaining(9_999), Some(20.0));
        assert_eq!(l.remaining(10_000), None);
        assert_eq!(
            Provider::default().freshness(&l, 10_000),
            Freshness::Expired
        );
    }

    #[test]
    fn stale_by_age_or_by_a_failed_read() {
        let l = lim(1.0, 1 << 40, Source::ClaudeQuery, 1_000);
        let mut p = Provider::default();
        assert_eq!(p.freshness(&l, 1_000 + STALE_MS), Freshness::Live);
        assert_eq!(p.freshness(&l, 1_001 + STALE_MS), Freshness::Stale);
        p.unverified_since = Some(2_000);
        assert_eq!(p.freshness(&l, 2_001), Freshness::Stale);
        let newer = Limit {
            at: 2_000,
            source: Source::CodexRollout,
            ..l
        };
        assert_eq!(
            p.freshness(&newer, 2_001),
            Freshness::Live,
            "reported after the failure"
        );
    }

    #[test]
    fn account_switch_clears_everything() {
        let mut p = Provider {
            account: Some("a".into()),
            ..Default::default()
        };
        p.merge(vec![lim(1.0, 1, Source::ClaudeQuery, 1)], true);
        p.set_account(None);
        assert_eq!(p.limits.len(), 1);
        p.set_account(Some("b".into()));
        assert!(p.limits.is_empty());
        assert_eq!(p.account.as_deref(), Some("b"));
    }

    #[test]
    fn complete_read_drops_removed_limits() {
        let mut p = Provider::default();
        p.merge(vec![lim(1.0, 1, Source::CodexQuery, 1)], true);
        let weekly = Limit {
            kind: Kind::Weekly,
            ..lim(2.0, 9, Source::CodexQuery, 2)
        };
        p.merge(vec![weekly], true);
        assert_eq!(p.limits.len(), 1);
        assert_eq!(p.limits[0].kind, Kind::Weekly);
    }

    #[test]
    fn windows_are_classified_by_length() {
        assert_eq!(Kind::from_minutes(Some(10080), Kind::Session), Kind::Weekly);
        assert_eq!(
            Kind::from_minutes(Some(43200), Kind::Session).label(),
            "30-day"
        );
        assert_eq!(Kind::from_minutes(None, Kind::Session), Kind::Session);
    }
}
