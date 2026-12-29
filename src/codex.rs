//! OpenAI adapter. ChatGPT and Codex draw on one allowance, so there is one set of limits.
//! 1. `codex app-server`: account-wide limits, plan, credits and daily tokens. Started per read.
//! 2. Rollout files: OpenAI's limits as returned with each response, plus tokens on this PC.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::child::JsonChild;
use crate::choice::{Effective, Effort, Model};
use crate::model::*;
use crate::tail::{Tailer, contains, is_log, recent_logs};
use crate::time::parse_iso;

/// A turn with no record for this long is treated as ended (crash, closed terminal).
const TURN_TIMEOUT_MS: i64 = 15 * 60_000;

pub fn home_dir() -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::home().join(".codex"))
}

/// The native binary. npm's `codex.cmd` is a Node.js launcher for it, which would cost a second process.
pub fn find_exe() -> Option<PathBuf> {
    let npm = std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("npm"));
    let shim = crate::find_in_path("codex.cmd").and_then(|p| p.parent().map(Path::to_owned));
    for dir in shim.into_iter().chain(npm) {
        let pkg = dir.join(r"node_modules\@openai\codex");
        for vendor in [
            pkg.join(r"node_modules\@openai\codex-win32-x64\vendor\x86_64-pc-windows-msvc"),
            pkg.join(r"vendor\x86_64-pc-windows-msvc"),
        ] {
            for sub in [r"bin\codex.exe", r"codex\codex.exe"] {
                let exe = vendor.join(sub);
                if exe.is_file() {
                    return Some(exe);
                }
            }
        }
    }
    crate::find_in_path("codex.exe")
}

/// Model and effort in Codex's configuration.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    /// In the user's own `config.toml`.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// After every other source of settings.
    pub effective: Effective,
    version: Option<String>,
}

/// What Codex says about models along with an account read, even if that fails.
#[derive(Default)]
pub struct Models {
    pub models: Vec<Model>,
    pub config: Option<Config>,
}

pub fn query(
    exe: &Path,
    cwd: &Path,
    found: &mut Models,
    now: impl Fn() -> i64,
) -> Result<Provider, Status> {
    let fail = |s: &str| Status::Failed(s.into());
    let mut c = JsonChild::spawn(exe, &["app-server"], cwd, Duration::from_secs(25))
        .map_err(|_| fail("Codex did not start"))?;
    c.send(
        &json!({"method": "initialize", "id": 0, "params": {"clientInfo":
        {"name": "usage_widget", "title": "Usage Widget", "version": env!("CARGO_PKG_VERSION")}}}),
    );
    let mut p = Provider::default();
    let (mut account, mut limits, mut usage) = (false, None, false);
    let (mut listed, mut config, mut pages) = (false, false, 0);
    while let Some(m) = c.recv() {
        let ok = m.get("error").is_none();
        match m["id"].as_i64() {
            Some(0) if ok => {
                c.send(&json!({"method": "initialized"}));
                c.send(
                    &json!({"method": "account/read", "id": 1, "params": {"refreshToken": false}}),
                );
                c.send(&json!({"method": "account/rateLimits/read", "id": 2}));
                c.send(&json!({"method": "account/usage/read", "id": 3}));
                c.send(&json!({"method": "model/list", "id": 4, "params": {}}));
                c.send(
                    &json!({"method": "config/read", "id": 5, "params": {"includeLayers": true}}),
                );
            }
            Some(0) => return Err(fail("Codex rejected the connection")),
            Some(1) => {
                account = true;
                let a = &m["result"]["account"];
                if ok && a.is_null() {
                    return Err(Status::SignedOut);
                }
                if ok && a["type"] != "chatgpt" {
                    return Err(Status::NoLimits);
                }
                p.plan = a["planType"].as_str().map(plan_name);
            }
            Some(2) if ok => limits = Some(parse_limits(&m["result"], now())),
            // Never read as a sign-out: `account/read` settles that, and this may be a network error.
            Some(2) => limits = Some(Err(fail("Usage is temporarily unavailable"))),
            // Optional extra: missing on older versions and some plans.
            Some(3) => {
                usage = true;
                p.account_day = m["result"]["dailyUsageBuckets"].as_array().and_then(|b| {
                    b.iter()
                        .filter_map(|d| {
                            Some((d["startDate"].as_str()?.to_owned(), d["tokens"].as_u64()?))
                        })
                        .max_by(|a, b| a.0.cmp(&b.0))
                });
            }
            Some(4) => {
                let r = &m["result"];
                found.models.extend(parse_models(&r["data"]));
                pages += 1;
                match r["nextCursor"].as_str().filter(|_| pages < 20) {
                    Some(next) => drop(c.send(
                        &json!({"method": "model/list", "id": 4, "params": {"cursor": next}}),
                    )),
                    None => listed = true,
                }
            }
            Some(5) => {
                config = true;
                found.config = ok.then(|| parse_config(&m["result"]));
            }
            _ => {}
        }
        if account && usage && limits.is_some() {
            if listed && config {
                break;
            }
            c.hurry(Duration::from_secs(3)); // Older versions may not answer these at all.
        }
    }
    let l = limits.unwrap_or_else(|| Err(fail("Codex did not answer")))?;
    p.plan = p.plan.or(l.plan);
    Ok(Provider {
        status: Status::Ok,
        account: l.account,
        limits: l.limits,
        credits: l.credits,
        synced_at: Some(now()),
        ..p
    })
}

fn parse_models(v: &Value) -> Vec<Model> {
    let model = |m: &Value| {
        let id = m["model"].as_str().or(m["id"].as_str())?;
        let efforts = m["supportedReasoningEfforts"].as_array();
        Some(Model {
            value: Some(id.into()),
            key: id.into(),
            name: m["displayName"].as_str().unwrap_or(id).into(),
            about: m["description"].as_str().unwrap_or("").into(),
            efforts: (efforts.into_iter().flatten())
                .filter_map(|e| {
                    Some(Effort {
                        id: e["reasoningEffort"].as_str()?.into(),
                        about: e["description"].as_str().unwrap_or("").into(),
                        savable: true,
                    })
                })
                .collect(),
            default_effort: m["defaultReasoningEffort"].as_str().map(Into::into),
            default: m["isDefault"] == true,
        })
    };
    (v.as_array().into_iter().flatten())
        .filter(|m| m["hidden"] != true)
        .filter_map(model)
        .collect()
}

fn parse_config(v: &Value) -> Config {
    let text = |v: &Value, k: &str| v[k].as_str().map(str::to_owned);
    let own = |l: &&Value| l["name"]["type"] == "user" && l["name"]["profile"].is_null();
    let user = (v["layers"].as_array().into_iter().flatten()).find(own);
    let null = Value::Null;
    let mine = user.map_or(&null, |l| &l["config"]);
    let origin = |k: &str| {
        let n = &v["origins"][k]["name"];
        match n["type"].as_str()? {
            "user" => n["profile"].as_str().map(|p| format!("profile {p}")),
            "project" => Some("a project setting".into()),
            "sessionFlags" => Some("a start option".into()),
            _ => Some("your organisation".into()),
        }
    };
    Config {
        model: text(mine, "model"),
        effort: text(mine, "model_reasoning_effort"),
        effective: Effective {
            model: text(&v["config"], "model"),
            effort: text(&v["config"], "model_reasoning_effort"),
            by: origin("model").or_else(|| origin("model_reasoning_effort")),
        },
        version: user.and_then(|l| text(l, "version")),
    }
}

/// Read the configuration, after changing model and effort in the user's `config.toml` if asked.
/// Codex edits the file itself, which keeps comments and refuses to overwrite a newer version.
pub fn configure(
    exe: &Path,
    cwd: &Path,
    set: Option<(Option<String>, Option<String>)>,
) -> (Option<Config>, Option<String>) {
    let fail = |s: &str| (None, Some(s.to_owned()));
    let Ok(mut c) = JsonChild::spawn(exe, &["app-server"], cwd, Duration::from_secs(20)) else {
        return fail("Codex did not start");
    };
    let mut id = 0;
    let mut ask = |method: &str, params: Value| -> Option<Value> {
        id += 1;
        c.send(&json!({"method": method, "id": id, "params": params}));
        loop {
            let m = c.recv()?;
            if m["id"] == id {
                if method == "initialize" {
                    c.send(&json!({"method": "initialized"}));
                }
                return Some(m);
            }
        }
    };
    ask(
        "initialize",
        json!({"clientInfo": {"name": "usage_widget", "title": "Usage Widget", "version": env!("CARGO_PKG_VERSION")}}),
    );
    let read = |ask: &mut dyn FnMut(&str, Value) -> Option<Value>| {
        let m = ask("config/read", json!({"includeLayers": true}))?;
        Some(m.get("result").map(parse_config))
    };
    const UNREADABLE: &str = "Codex cannot read its config.toml, so it was left unchanged";
    let mut now = match read(&mut ask) {
        Some(Some(c)) => c,
        Some(None) => return fail(UNREADABLE),
        None => return fail("Codex did not answer"),
    };
    let Some((model, effort)) = set else {
        return (Some(now), None);
    };
    let mut error = None;
    for _ in 0..3 {
        // A null removes the entry.
        let edit = |k: &str, v: &Option<String>| json!({"keyPath": k, "value": v, "mergeStrategy": "replace"});
        let answer = ask(
            "config/batchWrite",
            json!({"edits": [edit("model", &model), edit("model_reasoning_effort", &effort)], "expectedVersion": now.version}),
        );
        let conflict = answer.as_ref().is_some_and(|a| {
            a["error"]["data"]["config_write_error_code"] == "configVersionConflict"
        });
        error = match answer {
            Some(a) if a.get("error").is_none() => None,
            Some(_) if conflict => Some("Codex's settings keep changing. Please try again"),
            Some(_) => Some("Codex did not accept the change"),
            None => Some("Codex did not answer"),
        };
        match read(&mut ask) {
            Some(Some(c)) => now = c,
            _ => return fail(error.unwrap_or("Codex did not confirm the change")),
        }
        if !conflict {
            break;
        }
    }
    (Some(now), error.map(Into::into))
}

pub fn parse_limits(v: &Value, at: i64) -> Result<Provider, Status> {
    let main = &v["rateLimits"];
    let mut p = Provider {
        plan: main["planType"].as_str().map(plan_name),
        account: v["accountId"].as_str().map(|a| format!("{:x}", hash(a))),
        credits: credits(&main["credits"], "hasCredits"),
        ..Default::default()
    };
    let main_id = main["limitId"].as_str().unwrap_or("codex");
    push_windows(
        &mut p.limits,
        main,
        ["usedPercent", "windowDurationMins", "resetsAt"],
        None,
        at,
        Source::CodexQuery,
    );
    for (id, b) in v["rateLimitsByLimitId"].as_object().into_iter().flatten() {
        if id != main_id {
            let name = b["limitName"].as_str().unwrap_or(id);
            push_windows(
                &mut p.limits,
                b,
                ["usedPercent", "windowDurationMins", "resetsAt"],
                Some(name),
                at,
                Source::CodexQuery,
            );
        }
    }
    if !p.limits.is_empty() {
        Ok(p)
    } else if main.get("primary").is_some_and(Value::is_null) {
        Err(Status::NoLimits)
    } else {
        Err(Status::Failed("Usage format not recognised".into()))
    }
}

fn push_windows(
    out: &mut Vec<Limit>,
    b: &Value,
    keys: [&str; 3],
    scope: Option<&str>,
    at: i64,
    source: Source,
) {
    let two = b["primary"].is_object() && b["secondary"].is_object();
    for (slot, fallback) in [("primary", Kind::Session), ("secondary", Kind::Weekly)] {
        let w = &b[slot];
        let Some(used) = w[keys[0]].as_f64().filter(|u| u.is_finite() && *u >= 0.0) else {
            continue;
        };
        let mut kind = Kind::from_minutes(w[keys[1]].as_i64(), fallback);
        if let Some(name) = scope {
            kind = Kind::Scoped(if two {
                format!("{name} {}", kind.label().to_lowercase())
            } else {
                name.into()
            });
        }
        out.push(Limit {
            kind,
            used: used as f32,
            resets_at: w[keys[2]].as_i64(),
            source,
            at,
        });
    }
}

fn credits(c: &Value, has: &str) -> Option<String> {
    if c["unlimited"] == true {
        return Some("Unlimited".into());
    }
    match c[has].as_bool()? {
        true => c["balance"].as_str().map(|b| format!("{b} credits")),
        false => Some("None".into()),
    }
}

fn plan_name(id: &str) -> String {
    match id {
        // The names OpenAI's own programs show: Business is `team`, and `business` is Enterprise.
        "prolite" => "Pro 100".into(),
        "pro" => "Pro 200".into(),
        "promax" => "Pro 500".into(),
        "team" | "self_serve_business_usage_based" => "Business".into(),
        "self_serve_business_prolite" => "Business Premium".into(),
        "business" | "enterprise_cbp_usage_based" => "Enterprise".into(),
        _ => id
            .split('_')
            .filter(|w| !w.is_empty())
            .map(crate::claude::title_case)
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn hash(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq)]
struct Usage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    cached_input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
}

impl Usage {
    /// OpenAI counts cached tokens inside `input_tokens`.
    fn tokens(&self) -> Tokens {
        Tokens {
            input: self.input_tokens.saturating_sub(self.cached_input_tokens),
            output: self.output_tokens,
            cache_read: self.cached_input_tokens,
            cache_write: 0,
        }
    }
}

#[derive(Deserialize)]
struct Row<'a> {
    #[serde(borrow)]
    timestamp: Cow<'a, str>,
    #[serde(borrow, rename = "type")]
    kind: Cow<'a, str>,
    #[serde(borrow)]
    payload: Payload<'a>,
}
/// The only rollout fields that are deserialised.
#[derive(Deserialize)]
struct Payload<'a> {
    #[serde(borrow, default, rename = "type")]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    response_id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    model: Option<Cow<'a, str>>,
    #[serde(default)]
    effort: Option<Value>,
    #[serde(default)]
    usage: Option<Usage>,
    #[serde(default)]
    info: Option<Info>,
    #[serde(default)]
    rate_limits: Option<Value>,
}
#[derive(Deserialize)]
struct Info {
    total_token_usage: Option<Usage>,
    last_token_usage: Option<Usage>,
    model_context_window: Option<u64>,
}

#[derive(Default)]
struct Thread {
    /// Sums of per-response records, written by current versions.
    records: (Tokens, Tokens),
    /// Sums rebuilt from running totals, for versions without those records.
    totals: (Tokens, Tokens),
    last_total: Usage,
    context: Option<Context>,
    model: Option<String>,
    effort: Option<String>,
    turn_open: bool,
    last: i64,
}

impl Thread {
    /// (session, today)
    fn tokens(&self) -> (Tokens, Tokens) {
        if self.records.0.total() > 0 {
            self.records
        } else {
            self.totals
        }
    }
}

#[derive(Default)]
pub struct Local {
    tail: Tailer,
    day: i64,
    seen: HashSet<u64>,
    threads: HashMap<PathBuf, Thread>,
    /// Newest provider-reported limits found in the records, not yet merged.
    pub limits: Vec<Limit>,
    pub skipped: u64,
}

impl Local {
    pub fn scan(&mut self, day_start: i64) {
        *self = Local {
            day: day_start,
            ..Default::default()
        };
        for p in recent_logs(&home_dir().join("sessions"), day_start) {
            self.file_changed(&p);
        }
    }

    pub fn logs(&self) -> impl Iterator<Item = &PathBuf> {
        self.threads.keys()
    }

    pub fn file_changed(&mut self, path: &Path) {
        if !is_log(path) {
            return;
        }
        let mut tail = std::mem::take(&mut self.tail);
        let mut thread = self.threads.remove(path).unwrap_or_default();
        let _ = tail.read(path, |l| self.line(&mut thread, l));
        self.tail = tail;
        self.threads.insert(path.to_owned(), thread);
    }

    fn line(&mut self, t: &mut Thread, l: &[u8]) {
        // The record type is near the start, before any conversation content.
        let head = &l[..l.len().min(400)];
        const KINDS: [&[u8]; 6] = [
            b"\"token_count\"",
            b"\"token_usage_record\"",
            b"\"turn_context\"",
            b"\"task_started\"",
            b"\"task_complete\"",
            b"\"turn_aborted\"",
        ];
        if !KINDS.iter().any(|k| contains(head, k)) {
            return;
        }
        let Ok(r) = serde_json::from_slice::<Row>(l) else {
            self.skipped += 1;
            return;
        };
        let Some(at) = parse_iso(&r.timestamp) else {
            return;
        };
        let today = at >= self.day;
        t.last = t.last.max(at);
        let p = r.payload;
        match (r.kind.as_ref(), p.kind.as_deref()) {
            ("turn_context", _) => {
                t.model = p.model.map(|m| m.into_owned()).or(t.model.take());
                t.effort = p.effort.as_ref().and_then(Value::as_str).map(Into::into);
            }
            ("token_usage_record", _) => {
                if let (Some(id), Some(u)) = (p.response_id, p.usage)
                    && self.seen.insert(hash(&id))
                {
                    t.records.0.add(&u.tokens());
                    if today {
                        t.records.1.add(&u.tokens());
                    }
                }
            }
            ("event_msg", Some("task_started")) => t.turn_open = true,
            ("event_msg", Some("task_complete" | "turn_aborted")) => t.turn_open = false,
            ("event_msg", Some("token_count")) => {
                if let Some(i) = p.info {
                    if let Some(total) = i.total_token_usage
                        && total != t.last_total
                    {
                        let mut d = total.tokens();
                        d.sub(&t.last_total.tokens());
                        t.last_total = total;
                        t.totals.0.add(&d);
                        if today {
                            t.totals.1.add(&d);
                        }
                    }
                    if let Some(last) = i.last_token_usage {
                        t.context = Some(Context {
                            tokens: last.input_tokens + last.output_tokens,
                            window: i.model_context_window.filter(|w| *w > 0),
                        });
                    }
                }
                if let Some(rl) = p.rate_limits {
                    let main = rl["limit_id"].as_str().is_none_or(|id| id == "codex");
                    let scope = if main {
                        None
                    } else {
                        rl["limit_name"].as_str().or(rl["limit_id"].as_str())
                    };
                    let mut found = vec![];
                    push_windows(
                        &mut found,
                        &rl,
                        ["used_percent", "window_minutes", "resets_at"],
                        scope,
                        at,
                        Source::CodexRollout,
                    );
                    for n in found {
                        match self.limits.iter_mut().find(|c| c.kind == n.kind) {
                            Some(c) if n.at >= c.at => *c = n,
                            Some(_) => {}
                            None => self.limits.push(n),
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn agent(&self, now: i64) -> Agent {
        let mut a = Agent {
            known: home_dir().join("sessions").is_dir(),
            ..Default::default()
        };
        for t in self.threads.values() {
            a.today.add(&t.tokens().1);
            a.working += (t.turn_open && now - t.last < TURN_TIMEOUT_MS) as u32;
        }
        if let Some(t) = self
            .threads
            .values()
            .max_by_key(|t| t.last)
            .filter(|t| t.last > 0)
        {
            a.model = t.model.as_deref().map(model_name);
            a.effort = t.effort.clone();
            a.session = t.tokens().0;
            a.context = t.context;
            a.last_activity = Some(t.last);
        }
        a
    }

    /// When an open turn next times out, so the active count can be corrected without polling.
    pub fn next_timeout(&self, now: i64) -> Option<i64> {
        self.threads
            .values()
            .filter(|t| t.turn_open)
            .map(|t| t.last + TURN_TIMEOUT_MS)
            .filter(|t| *t > now)
            .min()
    }
}

/// `gpt-5.6-luna` -> `GPT-5.6 Luna`.
fn model_name(id: &str) -> String {
    let Some(rest) = id.strip_prefix("gpt-") else {
        return id.into();
    };
    let mut parts = rest.split('-').filter(|p| !p.is_empty());
    let mut out = format!("GPT-{}", parts.next().unwrap_or(""));
    for p in parts {
        out.push(' ');
        out.extend(
            p.chars()
                .enumerate()
                .map(|(i, c)| if i == 0 { c.to_ascii_uppercase() } else { c }),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(l: &mut Local, t: &mut Thread, rows: &[Value]) {
        for r in rows {
            l.line(t, r.to_string().as_bytes());
        }
    }
    fn count(ts: &str, total: u64, used: f64) -> Value {
        json!({"timestamp":ts,"type":"event_msg","payload":{"type":"token_count","info":{
            "total_token_usage":{"input_tokens":total,"cached_input_tokens":total/2,"output_tokens":1},
            "last_token_usage":{"input_tokens":50,"cached_input_tokens":0,"output_tokens":5},"model_context_window":258400},
            "rate_limits":{"limit_id":"codex","primary":{"used_percent":used,"window_minutes":300,"resets_at":99},
            "secondary":{"used_percent":18.0,"window_minutes":10080,"resets_at":999},"plan_type":"plus"}}})
    }
    fn record(id: &str) -> Value {
        json!({"timestamp":"2026-12-22T10:00:00Z","type":"token_usage_record","payload":{"response_id":id,"model":"m",
            "usage":{"input_tokens":100,"cached_input_tokens":40,"output_tokens":7,"total_tokens":107}}})
    }

    #[test]
    fn records_win_over_totals_and_deduplicate() {
        let (mut l, mut t) = (Local::default(), Thread::default());
        feed(
            &mut l,
            &mut t,
            &[
                record("a"),
                count("2026-12-22T10:00:01Z", 100, 1.0),
                record("a"),
                record("b"),
            ],
        );
        assert_eq!(
            t.tokens().0,
            Tokens {
                input: 120,
                output: 14,
                cache_read: 80,
                cache_write: 0
            }
        );
        assert_eq!(
            t.context,
            Some(Context {
                tokens: 55,
                window: Some(258_400)
            })
        );
    }

    #[test]
    fn running_totals_without_records_count_only_today() {
        let mut l = Local {
            day: parse_iso("2026-12-22T00:00:00Z").unwrap(),
            ..Default::default()
        };
        let mut t = Thread::default();
        feed(
            &mut l,
            &mut t,
            &[
                count("2026-12-21T23:00:00Z", 100, 1.0),
                count("2026-12-22T01:00:00Z", 100, 2.0), // repeated total
                count("2026-12-22T02:00:00Z", 300, 3.0),
            ],
        );
        assert_eq!(t.tokens().0.input, 150);
        assert_eq!(t.tokens().1.input, 100);
        assert_eq!(l.limits.len(), 2);
        assert_eq!(l.limits[0].used, 3.0);
    }

    #[test]
    fn older_record_does_not_replace_newer_limits() {
        let (mut l, mut t) = (Local::default(), Thread::default());
        feed(
            &mut l,
            &mut t,
            &[
                count("2026-12-22T10:00:00Z", 1, 30.0),
                count("2026-12-22T09:00:00Z", 2, 10.0),
            ],
        );
        assert_eq!(l.limits[0].used, 30.0);
    }

    #[test]
    fn turns_open_close_and_time_out() {
        let ev =
            |ts: &str, k: &str| json!({"timestamp":ts,"type":"event_msg","payload":{"type":k}});
        let (mut l, mut t) = (Local::default(), Thread::default());
        feed(
            &mut l,
            &mut t,
            &[ev("2026-12-22T10:00:00Z", "task_started")],
        );
        let at = t.last;
        l.threads.insert("x".into(), t);
        assert_eq!(l.agent(at + 1).working, 1);
        assert_eq!(l.next_timeout(at), Some(at + TURN_TIMEOUT_MS));
        assert_eq!(l.agent(at + TURN_TIMEOUT_MS).working, 0);
        let mut t = l.threads.remove(Path::new("x")).unwrap();
        feed(
            &mut l,
            &mut t,
            &[ev("2026-12-22T10:00:09Z", "turn_aborted")],
        );
        assert!(!t.turn_open);
    }

    #[test]
    fn real_limits_shape_and_extra_buckets() {
        let mut v: Value =
            serde_json::from_str(include_str!("../tests/fixtures/codex_rate_limits.json")).unwrap();
        let p = parse_limits(&v, 5).unwrap();
        assert_eq!(p.plan.as_deref(), Some("Plus"));
        assert_eq!(p.credits.as_deref(), Some("None"));
        assert_eq!(
            p.limits
                .iter()
                .map(|l| (l.kind.clone(), l.used))
                .collect::<Vec<_>>(),
            [(Kind::Session, 35.0), (Kind::Weekly, 12.0)]
        );
        // Weekly-only plans send the weekly window as `primary`.
        v["rateLimits"]["primary"] = v["rateLimits"]["secondary"].take();
        v["rateLimitsByLimitId"]["codex_spark"] = json!({"limitId":"codex_spark","limitName":"Spark","primary":{"usedPercent":4,"windowDurationMins":300,"resetsAt":null}});
        let p = parse_limits(&v, 5).unwrap();
        assert_eq!(
            p.limits.iter().map(|l| l.kind.clone()).collect::<Vec<_>>(),
            [Kind::Weekly, Kind::Scoped("Spark".into())]
        );
        assert_eq!(
            parse_limits(&json!({"rateLimits":{"primary":null,"secondary":null}}), 5),
            Err(Status::NoLimits)
        );
        assert!(matches!(
            parse_limits(&json!({"rateLimits":{"renamed":{}}}), 5),
            Err(Status::Failed(_))
        ));
    }

    #[test]
    fn corrupt_and_foreign_rows() {
        let (mut l, mut t) = (Local::default(), Thread::default());
        l.line(
            &mut t,
            br#"{"timestamp":"2026","type":"event_msg","payload":{"type":"token_count","info":{"#,
        );
        l.line(&mut t, br#"{"timestamp":"2026-12-22T10:00:00Z","type":"response_item","payload":{"type":"message","content":"task_started"}}"#);
        assert_eq!(l.skipped, 1);
        assert!(
            !t.turn_open,
            "conversation text must not look like an event"
        );
    }

    #[test]
    fn names() {
        assert_eq!(model_name("gpt-5.6-luna"), "GPT-5.6 Luna");
        assert_eq!(
            [
                "plus",
                "team",
                "self_serve_business_prolite",
                "business",
                "edu_pro"
            ]
            .map(plan_name),
            [
                "Plus",
                "Business",
                "Business Premium",
                "Enterprise",
                "Edu Pro"
            ]
        );
        assert_eq!(
            ["", "_a__b_", "\u{e9}"].map(plan_name),
            ["", "A B", "\u{c9}"]
        );
    }

    #[test]
    fn models_and_configuration_come_from_codex() {
        let m = parse_models(&json!([
            {"id": "a", "model": "gpt-a", "displayName": "GPT-A", "hidden": false, "isDefault": true,
             "defaultReasoningEffort": "low",
             "supportedReasoningEfforts": [{"reasoningEffort": "low", "description": "Fast"}, {"reasoningEffort": "ultra"}]},
            {"id": "b", "hidden": true}
        ]));
        assert_eq!(m.len(), 1, "hidden ones are left out");
        assert_eq!(m[0].value.as_deref(), Some("gpt-a"));
        assert_eq!((m[0].efforts.len(), m[0].default), (2, true));
        assert_eq!(m[0].efforts[0].about, "Fast");

        let user = json!({"name": {"type": "user", "profile": null}, "version": "v1", "config": {"model": "gpt-a"}});
        let c = parse_config(&json!({
            "config": {"model": "gpt-b", "model_reasoning_effort": "high"},
            "origins": {"model": {"name": {"type": "project"}}, "model_reasoning_effort": {"name": {"type": "user", "profile": null}}},
            "layers": [{"name": {"type": "project"}, "config": {"model": "gpt-b"}}, user]
        }));
        assert_eq!((c.model.as_deref(), c.effort), (Some("gpt-a"), None));
        assert_eq!(c.effective.model.as_deref(), Some("gpt-b"));
        assert_eq!(c.effective.by.as_deref(), Some("a project setting"));
        assert_eq!(c.version.as_deref(), Some("v1"));
        assert_eq!(parse_config(&json!({"config": {}})), Config::default());
    }
}
