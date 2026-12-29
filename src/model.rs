//! Normalised usage model. Every value keeps where it came from and when the provider reported it.

use serde::{Deserialize, Serialize};

use crate::choice::Choice;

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

    /// Plus, Pro and Business have one allowance for ChatGPT and Codex. On other plans, or while the
    /// plan is unknown, the limits are only known to be those of Codex.
    /// https://help.openai.com/en/articles/20001625
    pub fn shares_with_chatgpt(&self) -> bool {
        let shares = |p: &str| ["Plus", "Pro", "Business"].iter().any(|w| p.starts_with(w));
        self.plan.as_deref().is_some_and(shares)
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
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }
    pub fn add(&mut self, o: &Tokens) {
        self.input += o.input;
        self.output += o.output;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
    }
    pub fn sub(&mut self, o: &Tokens) {
        self.input = self.input.saturating_sub(o.input);
        self.output = self.output.saturating_sub(o.output);
        self.cache_read = self.cache_read.saturating_sub(o.cache_read);
        self.cache_write = self.cache_write.saturating_sub(o.cache_write);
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
    /// Reasoning effort of the newest session, by the tool's own name for it.
    pub effort: Option<String>,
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
    pub claude_choice: Choice,
    pub codex_choice: Choice,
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
    fn only_some_plans_share_their_allowance_with_chatgpt() {
        let shares = |plan: Option<&str>| {
            Provider {
                plan: plan.map(Into::into),
                ..Default::default()
            }
            .shares_with_chatgpt()
        };
        for p in ["Plus", "Pro", "Pro 500", "Business", "Business Premium"] {
            assert!(shares(Some(p)), "{p}");
        }
        for p in [
            "Free",
            "Go",
            "Edu",
            "Edu Plus",
            "Edu Pro",
            "Sci Plus",
            "Enterprise",
            "Unknown",
        ] {
            assert!(!shares(Some(p)), "{p}");
        }
        assert!(!shares(None));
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
