//! Anthropic adapter. Sources, best first:
//! 1. `get_usage` asked of the installed, unmodified Claude Code binary. Account-wide, no prompt.
//! 2. The result Claude Code itself last cached from that request.
//! 3. Status line telemetry, when the user installs the integration.
//! 4. Usage metadata in local session records: tokens and activity on this PC only.
//!
//! Credentials are never opened. Claude Code signs in with its own.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::child::JsonChild;
use crate::choice::{Effective, Effort, Model, Saved};
use crate::integration::{Lock, read_settings, settings_path, write_settings};
use crate::model::*;
use crate::tail::{Tailer, contains, is_log, recent_logs};
use crate::time::parse_iso;

pub fn config_dir() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::home().join(".claude"))
}

pub fn find_exe() -> Option<PathBuf> {
    let native = crate::home().join(r".local\bin\claude.exe");
    if native.is_file() {
        Some(native)
    } else {
        crate::find_in_path("claude.exe")
    }
}

/// Outcome of one account read.
pub type Read = Result<Provider, Status>;

/// What Claude Code says about models along with an account read, even if that fails.
#[derive(Default)]
pub struct Models {
    pub models: Vec<Model>,
    pub effective: Option<Effective>,
}

pub fn query(exe: &Path, cwd: &Path, found: &mut Models, now: impl Fn() -> i64) -> Read {
    let args = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        // No hooks, plugins, MCP servers, tools or session file: only the usage request runs.
        "--safe-mode",
        "--strict-mcp-config",
        "--no-session-persistence",
        "--tools",
        "",
    ];
    let fail = |s: &str| Status::Failed(s.into());
    let mut c = JsonChild::spawn(exe, &args, cwd, Duration::from_secs(25))
        .map_err(|_| fail("Claude Code did not start"))?;
    let ask = |id: &str, request: Value| json!({"type": "control_request", "request_id": id, "request": request});
    c.send(&ask("init", json!({"subtype": "initialize"})));
    c.send(&ask("settings", json!({"subtype": "get_settings"})));
    // skip_behaviors: leaves out the habit report, which would scan local transcripts.
    c.send(&ask(
        "usage",
        json!({"subtype": "get_usage", "skip_behaviors": true}),
    ));
    let (started, mut account) = (now(), None);
    while let Some(m) = c.recv() {
        let r = &m["response"];
        match r["request_id"].as_str() {
            Some("init") => {
                let i = &r["response"];
                found.models = parse_models(&i["models"]);
                account = account_key(
                    i["stored_login_organization_uuid"].as_str(),
                    i["account"]["email"].as_str(),
                );
            }
            Some("settings") if r["subtype"] == "success" => {
                found.effective = parse_effective(&r["response"]);
            }
            Some("usage") if r["subtype"] == "success" => {
                let mut p = parse_usage(&r["response"], now(), Source::ClaudeQuery)?;
                p.account = account;
                drop(c); // Waits for the exit, by which time the record of the fetch is written.
                return date_answer(p, record(), started);
            }
            Some("usage") => {
                return Err(fail(
                    "This Claude Code version does not support usage queries",
                ));
            }
            _ => {}
        }
    }
    Err(fail("Claude Code did not answer"))
}

/// Claude Code repeats its last answer for a minute, and for as long as it cannot reach the
/// provider, without saying so. Its record of the last fetch tells the difference.
fn date_answer(mut p: Provider, record: Option<Provider>, started: i64) -> Read {
    let Some(r) = record else {
        return Ok(p); // Nothing it could have repeated.
    };
    let fetched = r.synced_at.unwrap_or(0);
    let repeated = fetched < started
        && p.limits.iter().all(|l| {
            r.limits
                .iter()
                .all(|o| o.kind != l.kind || (o.used == l.used && o.resets_at == l.resets_at))
        });
    if repeated && started - fetched > 90_000 {
        return Err(Status::Failed(
            "Claude Code could not reach Anthropic".into(),
        ));
    }
    if repeated {
        p.synced_at = Some(fetched);
        p.limits.iter_mut().for_each(|l| l.at = fetched);
    }
    Ok(p)
}

/// Opaque identity of a sign-in. The organisation's random ID keeps the hash from being matched
/// against a guessed address.
fn account_key(organization: Option<&str>, email: Option<&str>) -> Option<String> {
    Some(format!(
        "{:x}",
        hash(&format!("{}/{}", organization?, email?))
    ))
}

pub fn parse_usage(v: &Value, at: i64, source: Source) -> Read {
    let plan = v["subscription_type"].as_str().map(title_case);
    let r = &v["rate_limits"];
    if !r.is_object() {
        return Err(if plan.is_none() {
            Status::SignedOut
        } else if v["rate_limits_available"] == false {
            Status::NoLimits
        } else {
            Status::Failed("Usage is temporarily unavailable".into())
        });
    }
    let mut p = Provider {
        status: Status::Ok,
        plan,
        synced_at: Some(at),
        ..Default::default()
    };
    let mut add = |kind: Kind, used: Option<f64>, resets: &Value| {
        if let Some(used) = used.filter(|u| u.is_finite() && *u >= 0.0) {
            let resets_at = resets.as_str().and_then(parse_iso).map(|ms| ms / 1000);
            p.limits.push(Limit {
                kind,
                used: used as f32,
                resets_at,
                source,
                at,
            });
        }
    };
    if let Some(rows) = r["limits"].as_array().filter(|a| !a.is_empty()) {
        for l in rows {
            let used = l["percent_precise"].as_f64().or(l["percent"].as_f64());
            let kind = match l["kind"].as_str().unwrap_or("") {
                "session" => Kind::Session,
                "weekly_all" => Kind::Weekly,
                // A row this version cannot name is dropped, not guessed at.
                _ => match scope_label(&l["scope"]) {
                    Some(name) => Kind::Scoped(name),
                    None => continue,
                },
            };
            add(kind, used, &l["resets_at"]);
        }
    } else {
        for (key, kind) in [
            ("five_hour", Kind::Session),
            ("seven_day", Kind::Weekly),
            ("seven_day_opus", Kind::Scoped("Opus".into())),
            ("seven_day_sonnet", Kind::Scoped("Sonnet".into())),
        ] {
            let w = &r[key];
            add(
                kind,
                w["utilization_precise"]
                    .as_f64()
                    .or(w["utilization"].as_f64()),
                &w["resets_at"],
            );
        }
    }
    if p.limits.is_empty() {
        return Err(Status::Failed("Usage format not recognised".into()));
    }
    for row in r["seven_day_breakdown"]["rows"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let (Some(n), Some(pct)) = (
            row["display_name"].as_str(),
            row["percent_of_limit"].as_f64(),
        ) {
            p.split.push((n.into(), pct as f32));
        }
    }
    let x = &r["extra_usage"];
    if x["is_enabled"] == false {
        p.credits = Some("Off".into());
    } else if x["is_enabled"] == true
        && let Some(used) = x["used_credits"].as_f64()
    {
        let scale = 10f64.powi(x["decimal_places"].as_i64().unwrap_or(2) as i32);
        let cur = x["currency"].as_str().unwrap_or("USD");
        p.credits = Some(match x["monthly_limit"].as_f64() {
            Some(m) => format!("{:.2} of {:.2} {cur}", used / scale, m / scale),
            None => format!("{:.2} {cur}", used / scale),
        });
    }
    Ok(p)
}

fn parse_models(v: &Value) -> Vec<Model> {
    let model = |m: &Value| {
        let value = m["value"].as_str()?;
        // The entry that stands for having chosen nothing.
        let default = value == "default";
        let about = m["description"].as_str().unwrap_or("");
        let levels = m["supportedEffortLevels"].as_array();
        Some(Model {
            value: (!default).then(|| value.into()),
            key: m["resolvedModel"].as_str().unwrap_or(value).into(),
            name: m["displayName"].as_str().unwrap_or(value).into(),
            about: about.into(),
            efforts: (levels.into_iter().flatten())
                .filter_map(|e| e.as_str().map(effort))
                .collect(),
            default_effort: None,
            default,
        })
    };
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(model)
        .collect()
}

/// Claude Code names its levels but does not describe them.
fn effort(id: &str) -> Effort {
    let about = match id {
        "low" => "Quickest answers, lightest reasoning",
        "medium" => "Balances speed and depth",
        "high" => "Deeper reasoning for complex work",
        "xhigh" => "Extra depth, uses more of your limits",
        "max" => "Only within a session: type /effort max",
        _ => "",
    };
    Effort {
        id: id.into(),
        about: about.into(),
        // Claude Code ignores `max` in its settings.
        savable: id != "max",
    }
}

fn parse_effective(v: &Value) -> Option<Effective> {
    let a = v["applied"].as_object()?;
    let text = |k: &str| a.get(k).and_then(Value::as_str).map(str::to_owned);
    // The strongest source comes last.
    let by = (v["sources"].as_array().into_iter().flatten().rev())
        .filter(|s| {
            ["model", "modelSettings"]
                .iter()
                .any(|k| !s["settings"][k].is_null())
        })
        .find_map(|s| match s["source"].as_str()? {
            "userSettings" => None,
            "policySettings" => Some("your organisation"),
            _ => Some("other Claude Code settings"),
        });
    Some(Effective {
        model: text("model"),
        effort: text("effort"),
        by: by.map(Into::into),
    })
}

/// A variable that outranks the settings in every session started from this user's desktop.
pub fn overriding_variable() -> Option<&'static str> {
    ["ANTHROPIC_MODEL", "CLAUDE_CODE_EFFORT_LEVEL"]
        .into_iter()
        .find(|v| std::env::var_os(v).is_some_and(|v| !v.is_empty()))
}

/// Model and efforts in Claude Code's user settings.
pub fn saved() -> Result<Saved, String> {
    load(&settings_path()).map(|(s, _)| saved_in(&s))
}

/// Short enough for the card.
fn load(path: &Path) -> Result<(Map<String, Value>, Vec<u8>), String> {
    read_settings(path).map_err(|_| "Claude Code's settings.json cannot be read".into())
}

fn saved_in(s: &Map<String, Value>) -> Saved {
    let by_model = s.get("modelSettings").and_then(Value::as_object);
    Saved {
        model: s.get("model").and_then(Value::as_str).map(Into::into),
        efforts: (by_model.into_iter().flatten())
            .filter_map(|(k, v)| Some((k.clone(), v["effortLevel"].as_str()?.into())))
            .collect::<BTreeMap<_, _>>(),
    }
}

/// Change the settings from `old` to `new`. Only the entries that differ are touched. Claude Code's
/// own request for this drops permission rules it cannot read, and does not take a model.
pub fn save(old: &Saved, new: &Saved) -> Result<Saved, String> {
    let path = settings_path();
    let backup = crate::settings::data_dir().join("claude-model-backup.json");
    save_at(&path, &backup, old, new)
}

fn save_at(path: &Path, backup: &Path, old: &Saved, new: &Saved) -> Result<Saved, String> {
    let _lock = Lock::take(path);
    let (mut s, read) = load(path)?;
    let kept =
        json!({"settings": path, "model": s.get("model"), "modelSettings": s.get("modelSettings")});
    edit(&mut s, old, new)?;
    if let Some(d) = backup.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    // Only what is changed: the rest of the file can hold secrets.
    crate::settings::write_atomic(backup, kept.to_string().as_bytes())
        .map_err(|e| format!("Could not save a backup: {e}"))?;
    write_settings(path, &s, &read)
        .map_err(|_| "settings.json changed meanwhile, or is protected")?;
    load(path).map(|(s, _)| saved_in(&s))
}

fn edit(s: &mut Map<String, Value>, old: &Saved, new: &Saved) -> Result<(), String> {
    const ODD: &str = "Unknown format in settings.json, left unchanged";
    if old.model != new.model {
        if s.get("model")
            .is_some_and(|m| !m.is_string() && !m.is_null())
        {
            return Err(ODD.into());
        }
        match &new.model {
            Some(m) => drop(s.insert("model".into(), json!(m))),
            None => drop(s.shift_remove("model")),
        }
    }
    let keys = old.efforts.keys().chain(new.efforts.keys());
    for key in keys.filter(|k| old.efforts.get(*k) != new.efforts.get(*k)) {
        let all = s.entry("modelSettings").or_insert_with(|| json!({}));
        let all = all.as_object_mut().ok_or(ODD)?;
        let one = all.entry(key.clone()).or_insert_with(|| json!({}));
        let one = one.as_object_mut().ok_or(ODD)?;
        match new.efforts.get(key) {
            Some(e) => drop(one.insert("effortLevel".into(), json!(e))),
            None => drop(one.shift_remove("effortLevel")),
        }
        // Leave no empty entries behind.
        if one.is_empty() {
            all.shift_remove(key);
        }
        if all.is_empty() {
            s.shift_remove("modelSettings");
        }
    }
    Ok(())
}

fn scope_label(v: &Value) -> Option<String> {
    match v {
        Value::Object(o) => ["display_name", "display_label", "label", "name"]
            .iter()
            .find_map(|k| o.get(*k)?.as_str().map(str::to_owned))
            .or_else(|| o.values().find_map(scope_label)),
        _ => None,
    }
}

pub fn title_case(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// Claude Code's record of its last usage fetch, if newer than `newer_than`.
/// Reading it can save starting the CLI.
pub fn cached(newer_than: i64) -> Option<Provider> {
    record().filter(|p| p.synced_at > Some(newer_than))
}

fn record() -> Option<Provider> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct File {
        cached_usage_utilization: Option<Cache>,
        oauth_account: Option<Account>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Cache {
        fetched_at_ms: i64,
        account_uuid: Option<String>,
        utilization: Value,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Account {
        account_uuid: Option<String>,
        organization_uuid: Option<String>,
        email_address: Option<String>,
    }
    let path = match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(d) => PathBuf::from(d).join(".claude.json"),
        None => crate::home().join(".claude.json"),
    };
    let f: File = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let (c, who) = (f.cached_usage_utilization?, f.oauth_account?);
    let account = account_key(
        who.organization_uuid.as_deref(),
        who.email_address.as_deref(),
    );
    // An answer that cannot be tied to the current sign-in is no use.
    if c.account_uuid.is_none() || c.account_uuid != who.account_uuid || account.is_none() {
        return None;
    }
    let p = parse_usage(
        &json!({"rate_limits": c.utilization}),
        c.fetched_at_ms,
        Source::ClaudeCache,
    )
    .ok()?;
    Some(Provider { account, ..p })
}

/// Fields forwarded by the optional status line integration. Nothing else is read or kept.
#[derive(Deserialize, Debug, Default)]
pub struct StatusLine {
    pub session_id: Option<String>,
    model: Option<SlModel>,
    cost: Option<SlCost>,
    context_window: Option<SlContext>,
    rate_limits: Option<HashMap<String, Option<SlWindow>>>,
}
#[derive(Deserialize, Debug, Default)]
struct SlModel {
    display_name: Option<String>,
}
#[derive(Deserialize, Debug, Default)]
struct SlCost {
    total_cost_usd: Option<f64>,
}
#[derive(Deserialize, Debug, Default)]
struct SlContext {
    context_window_size: Option<u64>,
    current_usage: Option<Usage>,
}
#[derive(Deserialize, Debug, Default)]
struct SlWindow {
    used_percentage: Option<f32>,
    resets_at: Option<i64>,
}

impl StatusLine {
    pub fn limits(&self, at: i64) -> Vec<Limit> {
        let Some(map) = &self.rate_limits else {
            return vec![];
        };
        [("five_hour", Kind::Session), ("seven_day", Kind::Weekly)]
            .into_iter()
            .filter_map(|(k, kind)| {
                let w = map.get(k)?.as_ref()?;
                let used = w.used_percentage.filter(|u| u.is_finite() && *u >= 0.0)?;
                Some(Limit {
                    kind,
                    used,
                    resets_at: w.resets_at,
                    source: Source::ClaudeStatusLine,
                    at,
                })
            })
            .collect()
    }
}

#[derive(Deserialize, Debug, Default, Clone, Copy)]
struct Usage {
    #[serde(default)]
    input_tokens: Option<u64>,
    #[serde(default)]
    output_tokens: Option<u64>,
    #[serde(default)]
    cache_read_input_tokens: Option<u64>,
    #[serde(default)]
    cache_creation_input_tokens: Option<u64>,
}

impl Usage {
    fn tokens(&self) -> Tokens {
        Tokens {
            input: self.input_tokens.unwrap_or(0),
            output: self.output_tokens.unwrap_or(0),
            cache_read: self.cache_read_input_tokens.unwrap_or(0),
            cache_write: self.cache_creation_input_tokens.unwrap_or(0),
        }
    }
    fn context(&self) -> u64 {
        let t = self.tokens();
        t.input + t.cache_read + t.cache_write
    }
}

/// The only transcript fields that are deserialised. Message text is skipped by the parser.
#[derive(Deserialize)]
struct Row<'a> {
    #[serde(borrow, rename = "type")]
    kind: Cow<'a, str>,
    #[serde(borrow)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(borrow, rename = "sessionId")]
    session: Option<Cow<'a, str>>,
    #[serde(default, rename = "isSidechain")]
    sidechain: bool,
    /// Any type, so that a change of format cannot make the row unreadable.
    #[serde(default)]
    effort: Option<Value>,
    #[serde(borrow)]
    message: Option<Message<'a>>,
}
#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    model: Option<Cow<'a, str>>,
    usage: Option<Usage>,
}

fn hash(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

#[derive(Default)]
struct Session {
    tokens: Tokens,
    last: i64,
    context: u64,
    model: Option<String>,
    effort: Option<String>,
    window: Option<u64>,
    cost: Option<f64>,
}

/// Where one response was counted, so that a changed copy of it can be corrected there.
struct Counted {
    tokens: Tokens,
    session: u64,
    today: bool,
}

/// Token accounting from local session records.
#[derive(Default)]
pub struct Local {
    tail: Tailer,
    day: i64,
    /// One entry per API response. Claude Code writes a row per content block, all repeating the
    /// same usage, and resumed sessions copy earlier rows.
    seen: HashMap<u64, Counted>,
    sessions: HashMap<u64, Session>,
    today: Tokens,
    pub skipped: u64,
}

impl Local {
    /// Start (or restart at midnight) from today's files only.
    pub fn scan(&mut self, day_start: i64) {
        *self = Local {
            day: day_start,
            ..Default::default()
        };
        for p in recent_logs(&config_dir().join("projects"), day_start) {
            self.file_changed(&p);
        }
    }

    pub fn file_changed(&mut self, path: &Path) {
        if !is_log(path) {
            return;
        }
        let mut tail = std::mem::take(&mut self.tail);
        let _ = tail.read(path, |l| self.line(l));
        self.tail = tail;
    }

    fn line(&mut self, l: &[u8]) {
        if !contains(l, b"\"usage\"") || !contains(l, b"\"assistant\"") {
            return;
        }
        let Ok(row) = serde_json::from_slice::<Row>(l) else {
            self.skipped += 1;
            return;
        };
        let (Some(at), Some(session), Some(msg)) = (
            row.timestamp.as_deref().and_then(parse_iso),
            row.session,
            row.message,
        ) else {
            return;
        };
        let (Some(id), Some(usage)) = (msg.id, msg.usage) else {
            return;
        };
        if row.kind != "assistant" || msg.model.as_deref() == Some("<synthetic>") {
            return;
        }
        let t = usage.tokens();
        let (session, today) = (hash(&session), at >= self.day);
        // A copy in another session belongs to the one that made the response.
        let first = self
            .seen
            .get(&hash(&id))
            .map(|c| (c.session, c.today, c.tokens));
        let (owner, counted_today) = first.map_or((session, today), |(s, d, _)| (s, d));
        let old = first.map(|f| f.2).unwrap_or_default();
        self.seen.insert(
            hash(&id),
            Counted {
                tokens: t,
                session: owner,
                today: counted_today,
            },
        );
        let sum = &mut self.sessions.entry(owner).or_default().tokens;
        sum.sub(&old);
        sum.add(&t);
        if counted_today {
            self.today.sub(&old);
            self.today.add(&t);
        }
        let s = self.sessions.entry(session).or_default();
        if at >= s.last {
            s.last = at;
            // A subagent has its own context; the session's is the main thread's.
            if !row.sidechain {
                s.context = usage.context();
                s.model = msg.model.map(|m| model_name(&m));
                s.effort = row.effort.as_ref().and_then(Value::as_str).map(Into::into);
            }
        }
    }

    pub fn status_line(&mut self, sl: &StatusLine, now: i64) {
        let Some(id) = &sl.session_id else { return };
        let s = self.sessions.entry(hash(id)).or_default();
        if let Some(c) = &sl.context_window {
            s.window = c.context_window_size.filter(|w| *w > 0);
            if let Some(u) = &c.current_usage {
                s.context = u.context();
                s.last = s.last.max(now);
            }
        }
        if let Some(n) = sl.model.as_ref().and_then(|m| m.display_name.clone()) {
            s.model = Some(n);
        }
        s.cost = sl.cost.as_ref().and_then(|c| c.total_cost_usd);
    }

    pub fn agent(&self) -> Agent {
        let known = config_dir().join("projects").is_dir();
        let mut a = Agent {
            known,
            working: working_sessions(),
            today: self.today,
            ..Default::default()
        };
        if let Some(s) = self
            .sessions
            .values()
            .max_by_key(|s| s.last)
            .filter(|s| s.last > 0)
        {
            a.model = s.model.clone();
            a.effort = s.effort.clone();
            a.session = s.tokens;
            a.context = (s.context > 0).then_some(Context {
                tokens: s.context,
                window: s.window,
            });
            a.cost_usd = s.cost;
            a.last_activity = Some(s.last);
        }
        a
    }
}

/// `claude-opus-5-6-20261120` -> `Opus 5.6`.
pub fn model_name(id: &str) -> String {
    let core = id.strip_prefix("claude-").unwrap_or(id);
    let mut parts = core.split('-');
    let family = title_case(parts.next().unwrap_or(core));
    let version: Vec<_> = parts
        .take_while(|p| p.len() < 3 && p.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    if version.is_empty() {
        family
    } else {
        format!("{family} {}", version.join("."))
    }
}

/// Count sessions Claude Code marks as busy whose process is the one that wrote the record.
fn working_sessions() -> u32 {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Rec {
        pid: u32,
        status: Option<String>,
        proc_start: Option<String>,
    }
    std::fs::read_dir(config_dir().join("sessions"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice::<Rec>(&std::fs::read(e.path()).ok()?).ok())
        .filter(|r| r.status.as_deref() == Some("busy"))
        .filter(|r| {
            crate::process_started(r.pid)
                .is_some_and(|t| r.proc_start.as_deref().is_none_or(|s| s == t.to_string()))
        })
        .count() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, ts: &str, session: &str, input: u64, side: bool) -> Vec<u8> {
        format!(
            r#"{{"type":"assistant","isSidechain":{side},"timestamp":"{ts}","sessionId":"{session}","message":{{"id":"{id}","model":"claude-opus-5-6","content":[{{"type":"text","text":"sec\"ret"}}],"usage":{{"input_tokens":{input},"output_tokens":5,"cache_read_input_tokens":100,"cache_creation_input_tokens":null}}}}}}"#
        )
        .into_bytes()
    }

    #[test]
    fn a_repeated_answer_keeps_the_time_it_was_fetched() {
        let answer = |used: f32, at| Provider {
            synced_at: Some(at),
            limits: vec![Limit {
                kind: Kind::Session,
                used,
                resets_at: Some(9_000),
                source: Source::ClaudeQuery,
                at,
            }],
            ..Default::default()
        };
        let start = 1_000_000;
        let at = |r: Read| r.unwrap().limits[0].at;
        let now = start + 900;
        // Fetched for this request, whatever the value.
        assert_eq!(
            at(date_answer(
                answer(43.0, now),
                Some(answer(43.0, start + 500)),
                start
            )),
            now
        );
        // Repeated within its minute: it is as old as the record says.
        assert_eq!(
            at(date_answer(
                answer(43.0, now),
                Some(answer(43.0, start - 40_000)),
                start
            )),
            start - 40_000
        );
        // Repeated for longer than that means there is no connection.
        assert!(matches!(
            date_answer(
                answer(43.0, now),
                Some(answer(43.0, start - 600_000)),
                start
            ),
            Err(Status::Failed(_))
        ));
        // A different value cannot come from the record, even if the record was not updated.
        assert_eq!(
            at(date_answer(
                answer(44.0, now),
                Some(answer(43.0, start - 600_000)),
                start
            )),
            now
        );
        assert_eq!(at(date_answer(answer(44.0, now), None, start)), now);
    }

    #[test]
    fn repeated_rows_count_once_across_sessions() {
        let mut l = Local {
            day: parse_iso("2026-12-22T00:00:00Z").unwrap(),
            ..Default::default()
        };
        for _ in 0..3 {
            l.line(&row("m1", "2026-12-22T10:00:00Z", "s1", 10, false));
        }
        l.line(&row("m0", "2026-12-21T10:00:00Z", "s1", 1000, false));
        l.line(&row("m2", "2026-12-22T10:05:00Z", "s1", 7, true));
        assert_eq!(
            l.today,
            Tokens {
                input: 17,
                output: 10,
                cache_read: 200,
                cache_write: 0
            }
        );
        let a = l.agent();
        assert_eq!(a.session.input, 1017);
        assert_eq!(
            a.context.unwrap().tokens,
            110,
            "subagent context is not the session's"
        );
        assert_eq!(a.model.as_deref(), Some("Opus 5.6"));
    }

    #[test]
    fn a_response_copied_into_a_resumed_session_stays_where_it_was_made() {
        let mut l = Local {
            day: parse_iso("2026-12-22T00:00:00Z").unwrap(),
            ..Default::default()
        };
        l.line(&row("m1", "2026-12-21T23:59:00Z", "old", 10, false));
        l.line(&row("m1", "2026-12-22T00:01:00Z", "new", 12, false));
        assert_eq!(l.today.total(), 0, "made yesterday");
        assert_eq!(l.sessions[&hash("old")].tokens.input, 12);
        assert_eq!(l.sessions[&hash("new")].tokens.total(), 0);
    }

    #[test]
    fn malformed_rows_are_skipped() {
        let mut l = Local::default();
        l.line(br#"{"type":"assistant","message":{"usage":{"input_tokens":"#);
        l.line(br#"{"type":"assistant","usage":7}"#);
        l.line(b"\xff\xfe \"assistant\" \"usage\"");
        assert_eq!(l.skipped, 2);
        assert_eq!(l.today.total(), 0);
    }

    #[test]
    fn real_answer_shape() {
        let v: Value =
            serde_json::from_str(include_str!("../tests/fixtures/claude_usage.json")).unwrap();
        let p = parse_usage(&v, 1, Source::ClaudeQuery).unwrap();
        assert_eq!(p.plan.as_deref(), Some("Pro"));
        assert_eq!(p.limits.len(), 3);
        assert_eq!(p.limit(&Kind::Session).unwrap().used, 42.5);
        assert_eq!(
            p.limit(&Kind::Session).unwrap().resets_at,
            Some(1_768_478_400)
        );
        assert_eq!(p.limit(&Kind::Scoped("Fable".into())).unwrap().used, 7.0);
        assert_eq!(p.split[0], ("Claude Code".into(), 20.0));
        assert_eq!(p.credits.as_deref(), Some("Off"));
    }

    #[test]
    fn older_shape_and_failures() {
        let old = json!({"subscription_type":"max","rate_limits":{"five_hour":{"utilization":5,"resets_at":null},"seven_day_opus":{"utilization":9,"resets_at":null}}});
        let p = parse_usage(&old, 1, Source::ClaudeQuery).unwrap();
        assert_eq!(
            p.limits.iter().map(|l| l.kind.label()).collect::<Vec<_>>(),
            ["Session", "Opus"]
        );
        let q = |v| parse_usage(&v, 1, Source::ClaudeQuery).unwrap_err();
        assert_eq!(
            q(json!({"subscription_type":null,"rate_limits":null})),
            Status::SignedOut
        );
        assert_eq!(
            q(json!({"subscription_type":"pro","rate_limits_available":false,"rate_limits":null})),
            Status::NoLimits
        );
        assert!(matches!(
            q(json!({"subscription_type":"pro","rate_limits":{"renamed":1}})),
            Status::Failed(_)
        ));
    }

    #[test]
    fn status_line_fields() {
        let sl: StatusLine = serde_json::from_value(json!({
            "session_id":"s","transcript_path":"x","model":{"id":"m","display_name":"Opus"},
            "cost":{"total_cost_usd":0.5},
            "context_window":{"context_window_size":200000,"current_usage":{"input_tokens":1,"output_tokens":2,"cache_creation_input_tokens":3,"cache_read_input_tokens":4}},
            "rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1738425600},"spend_limit":null}
        }))
        .unwrap();
        assert_eq!(sl.limits(9).len(), 1);
        let mut l = Local::default();
        l.status_line(&sl, 9);
        let a = l.agent();
        assert_eq!(
            a.context,
            Some(Context {
                tokens: 8,
                window: Some(200_000)
            })
        );
        assert_eq!(a.cost_usd, Some(0.5));
    }

    #[test]
    fn model_names() {
        assert_eq!(model_name("claude-opus-5-6"), "Opus 5.6");
        assert_eq!(model_name("claude-haiku-5-5-20260901"), "Haiku 5.5");
        assert_eq!(model_name("custom"), "Custom");
    }

    #[test]
    fn models_and_efforts_come_from_claude_code() {
        let m = parse_models(&json!([
            {"value": "default", "resolvedModel": "claude-opus-5-6", "displayName": "Default (recommended)",
             "description": "Opus 5.6 \u{b7} For everyday tasks", "supportedEffortLevels": ["low", "max"]},
            {"value": "claude-haiku-4-5", "displayName": "Haiku 4.5"},
            {"displayName": "no value"}
        ]));
        assert_eq!(m.len(), 2);
        assert_eq!((&m[0].value, m[0].default), (&None, true));
        assert_eq!(m[0].key, "claude-opus-5-6");
        let savable: Vec<_> = m[0].efforts.iter().map(|e| e.savable).collect();
        assert_eq!(savable, [true, false]);
        assert!(m[1].efforts.is_empty() && m[1].key == "claude-haiku-4-5");
        assert!(parse_models(&Value::Null).is_empty());

        let from = |source: &str| {
            let v = json!({"applied": {"model": "claude-opus-5-6", "effort": null},
                "sources": [{"source": source, "settings": {"model": "x"}}]});
            parse_effective(&v).unwrap()
        };
        assert_eq!(
            from("policySettings").by.as_deref(),
            Some("your organisation")
        );
        assert_eq!(
            (from("userSettings").by, from("userSettings").effort),
            (None, None)
        );
        assert_eq!(parse_effective(&json!({})), None);
    }

    #[test]
    fn only_model_and_effort_change_in_the_settings() {
        let d = std::env::temp_dir().join(format!("usage-widget-choice-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (f, b) = (d.join("settings.json"), d.join("backup.json"));
        // In Claude Code's own layout, with a rule and a key this widget does not know.
        let original = r#"{
  "zeta": {
    "deep": [
      1.5,
      null
    ]
  },
  "permissions": {
    "allow": [
      "Bash(git *)",
      "not a valid rule ((("
    ]
  },
  "hooks": {},
  "env": {
    "TOKEN": "secret"
  },
  "statusLine": {
    "type": "command",
    "command": "mine"
  },
  "modelSettings": {
    "claude-opus-5-6": {
      "autoCompactWindow": 500000
    }
  }
}
"#;
        std::fs::write(&f, original).unwrap();
        let none = Saved::default();
        let mut some = Saved {
            model: Some("claude-opus-5-5".into()),
            ..Default::default()
        };
        some.efforts.insert("claude-opus-5-6".into(), "high".into());
        some.efforts.insert("claude-opus-5-5".into(), "low".into());
        assert_eq!(save_at(&f, &b, &none, &some).unwrap(), some);
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("not a valid rule (((") && text.contains("500000"));
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["modelSettings"]["claude-opus-5-6"]["effortLevel"], "high");
        assert!(!std::fs::read_to_string(&b).unwrap().contains("secret"));
        // A setting changed by another program in between is not undone with ours.
        std::fs::write(&f, text.replace("\"mine\"", "\"theirs\"")).unwrap();
        assert_eq!(save_at(&f, &b, &some, &none).unwrap(), none);
        let after = std::fs::read_to_string(&f).unwrap();
        assert_eq!(
            after,
            original.replace("\"mine\"", "\"theirs\""),
            "back to the byte"
        );

        for bad in [
            "{ broken",
            "[1]",
            r#"{"model": 5}"#,
            r#"{"modelSettings": [1]}"#,
        ] {
            std::fs::write(&f, bad).unwrap();
            assert!(save_at(&f, &b, &none, &some).is_err(), "{bad}");
            assert_eq!(std::fs::read_to_string(&f).unwrap(), bad);
        }
        std::fs::remove_file(&f).unwrap();
        assert_eq!(save_at(&f, &b, &none, &some).unwrap(), some, "no file yet");
        std::fs::remove_dir_all(d).unwrap();
    }
}
