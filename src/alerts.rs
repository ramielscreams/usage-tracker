//! Threshold notifications, at most once per level and allowance window.

use std::collections::BTreeMap;

use crate::model::{Fault, Freshness, Host, Kind, Limit, ModelUse, Nvidia, Provider, Source};
use crate::settings::Alerted;

const LEVELS: [u8; 3] = [100, 90, 75];

#[derive(Debug, PartialEq)]
pub struct Alert {
    pub title: String,
    pub text: String,
}

/// NVIDIA reports no percentages, so only refusals are worth a word: once per model, reason and hour.
pub fn check_nvidia(
    n: &Nvidia,
    name: impl Fn(&ModelUse) -> String,
    seen: &mut BTreeMap<String, Alerted>,
    now: i64,
) -> Vec<Alert> {
    const FRESH: i64 = 2 * 60_000;
    seen.retain(|k, a| !k.starts_with("NVIDIA/") || a.resets_at * 1000 > now);
    let mut out = vec![];
    for m in n.models.iter().filter(|m| m.host == Host::Nvidia) {
        let Some((_, fault)) = m
            .fault
            .filter(|(at, f)| now - at < FRESH && *f != Fault::Other)
        else {
            continue;
        };
        let key = format!("NVIDIA/{}/{}", m.id, fault.label());
        let next = Alerted {
            resets_at: now / 1000 + 3600,
            level: 1,
        };
        if seen.insert(key.clone(), next).is_some_and(|old| {
            seen.insert(key, old);
            true
        }) {
            continue;
        }
        let text = match m.wait_until.filter(|t| *t > now) {
            Some(t) => format!(
                "NVIDIA asked to wait {}.",
                crate::time::countdown((t - now) / 1000)
            ),
            None => "The last request through OpenCode was refused.".into(),
        };
        out.push(Alert {
            title: format!("{}: {}", name(m), fault.label().to_lowercase()),
            text,
        });
    }
    out
}

/// Updates `seen` and returns what to show. `seen` advances even while notifications are off, so
/// turning them on does not replay old thresholds.
pub fn check(
    name: &str,
    p: &Provider,
    seen: &mut BTreeMap<String, Alerted>,
    now: i64,
) -> Vec<Alert> {
    let mut out = vec![];
    for l in &p.limits {
        if p.freshness(l, now) != Freshness::Live || l.source == Source::ClaudeCache {
            continue;
        }
        let key = format!("{name}/{}", l.kind.label());
        let level = LEVELS
            .into_iter()
            .find(|t| l.used >= *t as f32)
            .unwrap_or(0);
        let resets_at = l.resets_at.unwrap_or(0);
        let prev = seen.get(&key).copied().unwrap_or_default();
        // Providers report the same reset with small differences; a later one is a new window.
        // An idle window has no reset time at all.
        let untimed = l.resets_at.is_none() && prev.resets_at == 0;
        let new_window =
            !untimed && (prev.resets_at * 1000 <= now || resets_at > prev.resets_at + 120);
        let known = if new_window { 0 } else { prev.level };
        if new_window && prev.level >= 75 && level < 75 {
            out.push(Alert {
                title: format!("{name} allowance reset"),
                text: format!("{} is available again.", describe(l)),
            });
        }
        if level > known {
            let text = match (level, l.resets_at) {
                (_, Some(r)) => format!(
                    "{} · resets in {}",
                    describe(l),
                    crate::time::countdown(r - now / 1000)
                ),
                _ => describe(l),
            };
            let title = if level == 100 {
                format!("{name} allowance used up")
            } else {
                format!("{name} at {}%", l.used.floor() as u32)
            };
            out.push(Alert { title, text });
        }
        let next = Alerted {
            resets_at: if new_window {
                resets_at
            } else {
                prev.resets_at
            },
            level: level.max(known),
        };
        if next.level == 0 {
            seen.remove(&key);
        } else {
            seen.insert(key, next);
        }
    }
    out
}

fn describe(l: &Limit) -> String {
    match &l.kind {
        Kind::Scoped(s) => format!("{s} allowance"),
        k => format!("{} allowance", k.label()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(used: f32, resets_at: i64, at: i64) -> Provider {
        Provider {
            limits: vec![Limit {
                kind: Kind::Session,
                used,
                resets_at: Some(resets_at),
                source: Source::CodexQuery,
                at,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn each_level_once_per_window() {
        let mut s = BTreeMap::new();
        let mut n = |used, resets, now| {
            check("Claude", &p(used, resets, now), &mut s, now)
                .into_iter()
                .map(|a| a.title)
                .collect::<Vec<_>>()
        };
        assert!(n(50.0, 1000, 1).is_empty());
        assert_eq!(n(76.0, 1000, 2), ["Claude at 76%"]);
        assert!(
            n(80.0, 1001, 3).is_empty(),
            "jittered reset time is the same window"
        );
        assert_eq!(
            n(100.0, 1000, 4),
            ["Claude allowance used up"],
            "90% is skipped, not queued"
        );
        assert!(n(100.0, 1000, 5).is_empty());
        assert!(
            n(74.0, 1000, 6).is_empty(),
            "a provider correction is not a reset"
        );
        assert!(n(91.0, 1000, 7).is_empty());
        assert_eq!(n(2.0, 19_000, 1_000_001), ["Claude allowance reset"]);
        assert!(n(3.0, 19_000, 1_000_002).is_empty());
    }

    #[test]
    fn stale_and_expired_values_are_silent() {
        let mut s = BTreeMap::new();
        assert!(check("X", &p(95.0, 1 << 40, 0), &mut s, 60 * 60_000).is_empty());
        assert!(check("X", &p(95.0, 1, 1_000), &mut s, 2_000).is_empty());
        assert!(s.is_empty());
    }

    #[test]
    fn a_limit_without_reset_time_alerts_once() {
        let mut s = BTreeMap::new();
        let mut q = p(80.0, 0, 1);
        q.limits[0].resets_at = None;
        assert_eq!(check("X", &q, &mut s, 1).len(), 1);
        assert!(check("X", &q, &mut s, 2).is_empty());
    }

    #[test]
    fn an_nvidia_refusal_is_told_once_an_hour() {
        let now = 1_800_000_000_000;
        let model = |fault, at| ModelUse {
            id: "nvidia/x".into(),
            fault: Some((at, fault)),
            wait_until: Some(now + 120_000),
            ..Default::default()
        };
        let n = |m| Nvidia {
            models: vec![m],
            ..Default::default()
        };
        let mut seen = BTreeMap::new();
        let mut told = |n: &Nvidia, now| check_nvidia(n, |m| m.id.clone(), &mut seen, now);
        let limited = n(model(Fault::RateLimited, now - 1000));
        let first = told(&limited, now);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].title, "nvidia/x: rate limited");
        assert_eq!(first[0].text, "NVIDIA asked to wait 2m.");
        assert!(told(&limited, now + 5000).is_empty());
        assert_eq!(told(&n(model(Fault::Quota, now)), now + 5000).len(), 1);
        // Old ones, as after a restart, and plain errors are not worth a word.
        assert!(told(&n(model(Fault::Refused, now - 600_000)), now).is_empty());
        assert!(told(&n(model(Fault::Other, now)), now).is_empty());
        let later = now + 3_700_000;
        assert_eq!(told(&n(model(Fault::RateLimited, later)), later).len(), 1);
    }
}
