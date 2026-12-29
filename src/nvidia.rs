//! The NVIDIA adapter: account, published limits and hosted models, all from NVIDIA's own servers.
//! Nothing here sends a prompt. The key goes to NVIDIA's account and function services only.

use serde::Deserialize;

use crate::model::{Cap, Provider, Status};
use crate::net::{Answer, Client};
use crate::secret;

/// Which account, services and permissions a key has.
const CALLER: &str = "https://api.ngc.nvidia.com/v3/keys/get-caller-info";
const PROGRAM: &str = "https://api.ngc.nvidia.com/v2/users/me/developer-programs";
/// The functions behind the hosted models, with their state.
const FUNCTIONS: &str = "https://api.nvcf.nvidia.com/v2/nvcf/functions?visibility=public";
/// What build.nvidia.com shows as "Your API Rate Limits". Public, like the model list.
const LIMITS: &str = "https://build.nvidia.com/api/runtime/content/copy.yaml";
const LIST: &str = "https://integrate.api.nvidia.com/v1/models";

pub mod kind {
    pub const TEXT: u16 = 1;
    pub const CODING: u16 = 2;
    pub const REASONING: u16 = 4;
    pub const VISION: u16 = 8;
    pub const IMAGE: u16 = 16;
    pub const AUDIO: u16 = 32;
    pub const VIDEO: u16 = 64;
    pub const EMBEDDING: u16 = 128;
    pub const RERANKING: u16 = 256;
    pub const CLASSIFICATION: u16 = 512;
    pub const TRANSLATION: u16 = 1024;
    pub const SAFETY: u16 = 2048;
    pub const ALL: [(u16, &str); 12] = [
        (TEXT, "Text"),
        (CODING, "Coding"),
        (REASONING, "Reasoning"),
        (VISION, "Vision"),
        (IMAGE, "Images"),
        (AUDIO, "Audio"),
        (VIDEO, "Video"),
        (EMBEDDING, "Embeddings"),
        (RERANKING, "Reranking"),
        (CLASSIFICATION, "Classification"),
        (TRANSLATION, "Translation"),
        (SAFETY, "Safety"),
    ];
}

/// What NVIDIA reports about the function behind a model.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Active,
    Degraded,
    Inactive,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub kinds: u16,
    pub context: Option<u64>,
    /// `None` where no function carries the model's name.
    pub state: Option<State>,
}

impl Model {
    pub fn from_id(id: &str) -> Self {
        Self {
            id: id.into(),
            name: pretty(plain(id)),
            kinds: kinds_from_name(slug(id)),
            ..Default::default()
        }
    }
    pub fn developer(&self) -> &str {
        self.id.split_once('/').map_or("", |(d, _)| d)
    }
    /// First word of the model's name: "nemotron", "qwen", "llama".
    pub fn family(&self) -> &str {
        let slug = plain(&self.id);
        let end = slug.find(|c: char| !c.is_ascii_alphabetic());
        &slug[..end.unwrap_or(slug.len())]
    }
}

#[derive(Deserialize)]
struct List {
    data: Vec<Listed>,
}

#[derive(Deserialize)]
struct Listed {
    id: String,
    context_window: Option<u64>,
    model_type: Option<String>,
    #[serde(default)]
    supports_thinking: bool,
}

#[derive(Deserialize, Default)]
struct Functions {
    functions: Vec<Function>,
}

#[derive(Deserialize)]
struct Function {
    name: String,
    status: String,
}

/// NVIDIA's list in alphabetical order. An empty or unreadable one is a failed read.
fn models(list: &[u8], functions: &[u8]) -> Option<Vec<Model>> {
    let list = serde_json::from_slice::<List>(list).ok()?.data;
    let functions = serde_json::from_slice::<Functions>(functions).unwrap_or_default();
    let mut v: Vec<Model> = list
        .into_iter()
        .map(|a| {
            let mut m = Model::from_id(&a.id);
            m.context = a.context_window.filter(|c| *c > 0);
            if a.model_type.as_deref() == Some("vlm") {
                m.kinds |= kind::VISION;
            }
            if a.supports_thinking {
                m.kinds |= kind::REASONING;
            }
            // Several versions share a name; one that runs is enough.
            let key = key(slug(&a.id));
            m.state = functions
                .functions
                .iter()
                .filter(|f| self::key(&f.name) == key)
                .map(|f| match f.status.as_str() {
                    "ACTIVE" => State::Active,
                    "INACTIVE" => State::Inactive,
                    _ => State::Degraded,
                })
                .min_by_key(|s| *s as u8);
            m
        })
        .collect();
    v.sort_by(|a, b| slug(&a.id).cmp(slug(&b.id)));
    (!v.is_empty()).then_some(v)
}

/// "10,000 requests per day" -> 10000.
fn number(text: &str) -> Option<u64> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let digits: String = text[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ',')
        .filter(|c| *c != ',')
        .collect();
    digits.parse().ok().filter(|n| *n > 0)
}

/// `None` when the answer is not the expected one, empty when it names no numbers.
fn caps(body: &[u8], now: i64) -> Option<Vec<Cap>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Limits {
        requests_per_minute: Option<String>,
        requests_per_day: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Copy {
        rate_limits: Limits,
    }
    let Copy { rate_limits: l } = serde_json::from_slice(body).ok()?;
    let caps = [
        (l.requests_per_day, "Daily"),
        (l.requests_per_minute, "Minute"),
    ]
    .into_iter()
    .filter_map(|(text, label)| {
        Some(Cap {
            label: label.into(),
            max: number(&text?)?,
            at: now,
        })
    });
    Some(caps.collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Caller {
    user_id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    products: Vec<String>,
}

/// What a failed answer means for the next attempt.
fn refusal(a: Option<&Answer>) -> Status {
    match a {
        None => Status::Failed("NVIDIA could not be reached".into()),
        Some(a) => match (a.status, a.retry_after) {
            (401 | 403, _) => Status::KeyRefused,
            (429 | 503, Some(s)) if s > 0 => Status::Wait(s.min(24 * 3600)),
            (s, _) => Status::Failed(format!("NVIDIA answered with error {s}")),
        },
    }
}

fn account(caller: Caller, developer: bool) -> Provider {
    use std::hash::{DefaultHasher, Hash, Hasher};
    // Enough to notice another account, without keeping who it is.
    let account = caller.user_id.map(|id| {
        let mut h = DefaultHasher::new();
        id.hash(&mut h);
        format!("{:x}", h.finish())
    });
    let kind = match caller.kind.as_deref() {
        Some("PERSONAL_KEY") => "Personal key",
        Some("SERVICE_KEY") => "Service key",
        _ => "Key",
    };
    // NVIDIA's name for "Public API Endpoints", the hosted models.
    let hosted = caller.products.iter().any(|p| p == "ai-foundations");
    let access = if hosted {
        "may use hosted models"
    } else {
        "no access to hosted models"
    };
    Provider {
        status: Status::Ok,
        account,
        plan: Some(
            if developer {
                "Developer Program"
            } else {
                "API"
            }
            .into(),
        ),
        extra: vec![(
            "API key".into(),
            format!("{kind}, {access}"),
            "Accepted".into(),
        )],
        ..Default::default()
    }
}

/// Development builds can be pointed at a stand-in on this PC, which gets the host in the path.
fn address(url: &str) -> String {
    match std::env::var("USAGE_WIDGET_NVIDIA") {
        Ok(base) if cfg!(debug_assertions) && base.starts_with("http://127.0.0.1:") => {
            url.replacen("https:/", &base, 1)
        }
        _ => url.into(),
    }
}

/// The account, and the hosted models if their list could be read.
pub fn query(now: impl Fn() -> i64) -> (Result<Provider, Status>, Option<Vec<Model>>) {
    let Some(net) = Client::new() else {
        return (Err(refusal(None)), None);
    };
    let get = |url: &str, key: Option<&str>| {
        net.send(&address(url), key, None)
            .filter(|a| a.status == 200)
            .map(|a| a.body)
            .unwrap_or_default()
    };
    let list = |key: Option<&str>| {
        let functions = key.map(|k| get(FUNCTIONS, Some(k))).unwrap_or_default();
        models(&get(LIST, None), &functions)
    };
    let key = secret::key();
    let caller = match key.as_deref() {
        None => Err(Status::NoKey),
        Some(k) if !secret::plausible(k) => Err(Status::KeyRefused),
        Some(k) => {
            let form = format!("credentials={k}");
            match net.send(&address(CALLER), Some(k), Some(&form)) {
                Some(a) if a.status == 200 => serde_json::from_slice::<Caller>(&a.body)
                    .map_err(|_| Status::Failed("NVIDIA's answer was not understood".into())),
                a => Err(refusal(a.as_ref())),
            }
        }
    };
    match caller {
        // Without a connection the public list cannot be read either.
        Err(s @ (Status::Failed(_) | Status::Wait(_))) => (Err(s), None),
        Err(s) => (Err(s), list(None)),
        Ok(caller) => {
            let key = key.as_deref();
            let program = get(PROGRAM, key);
            let developer = serde_json::from_slice::<serde_json::Value>(&program)
                .is_ok_and(|v| v["isRdpMember"] == true);
            let p = account(caller, developer);
            let limits = get(LIMITS, None);
            let at = now();
            // The limits are what is shown, so without them the read has failed.
            let account = match caps(&limits, at) {
                Some(c) => Ok(Provider {
                    caps: c,
                    synced_at: Some(at),
                    ..p
                }),
                None => Err(Status::Failed("NVIDIA's limits could not be read".into())),
            };
            (account, list(key))
        }
    }
}

fn slug(id: &str) -> &str {
    id.split_once('/').map_or(id, |(_, s)| s)
}

/// The name in the id, without the prefix that a few carry.
fn plain(id: &str) -> &str {
    let s = slug(id);
    s.strip_prefix("ai-").unwrap_or(s)
}

/// `nemotron-3.5-embed-1b` and its function `ai-nemotron-3_5-embed-1b` become equal.
fn key(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    let name = name.strip_prefix("ai-").unwrap_or(&name);
    name.chars().filter(char::is_ascii_alphanumeric).collect()
}

/// What the name says about the purpose, for models no list describes.
fn kinds_from_name(slug: &str) -> u16 {
    let s = slug.to_ascii_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| s.contains(w));
    let mut k = 0;
    for (words, bit) in [
        (&["embed", "nvclip"][..], kind::EMBEDDING),
        (&["rerank"], kind::RERANKING),
        (&["guard", "safety", "topic-control"], kind::SAFETY),
        (&["translate", "nmt"], kind::TRANSLATION),
        (
            &["detect", "pii", "decision", "decider", "classif"],
            kind::CLASSIFICATION,
        ),
        (&["video"], kind::VIDEO),
        (&["coder", "codestral"], kind::CODING),
        (&["reason"], kind::REASONING),
        (&["tts", "asr", "voice", "speech", "parakeet"], kind::AUDIO),
        (&["-it", "instruct", "chat"], kind::TEXT),
    ] {
        k |= if any(words) { bit } else { 0 };
    }
    // An instruction-tuned translator is still a translator.
    if k & !(kind::TEXT | kind::REASONING) != 0 {
        k &= !kind::TEXT;
    }
    k
}

/// `nemotron-3-ultra-550b-a55b` -> `Nemotron 3 Ultra 550B A55B`.
fn pretty(slug: &str) -> String {
    let word = |w: &str| {
        let letters = w.bytes().filter(u8::is_ascii_alphabetic).count();
        let upper =
            w.len() - letters > 0 && letters <= 2 || matches!(w, "it" | "tts" | "asr" | "vl");
        match w.chars().next() {
            Some('v') if letters == 1 => w.into(), // A version, "v2".
            Some(_) if upper => w.to_ascii_uppercase(),
            Some(c) => c.to_ascii_uppercase().to_string() + &w[c.len_utf8()..],
            None => String::new(),
        }
    };
    slug.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(word)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTED: &[u8] = include_bytes!("../tests/fixtures/nvidia-models.json");
    const FUNCS: &[u8] = include_bytes!("../tests/fixtures/nvidia-functions.json");

    #[test]
    fn models_carry_the_state_of_their_function() {
        let v = models(LISTED, FUNCS).unwrap();
        let of = |id: &str| {
            v.iter()
                .find(|m| m.id == id)
                .unwrap_or_else(|| panic!("{id}"))
        };
        let state = |id| of(id).state;
        assert_eq!(
            state("nvidia/nemotron-3-ultra-550b-a55b"),
            Some(State::Inactive)
        );
        assert_eq!(state("nvidia/nemotron-3.5-embed-1b"), Some(State::Degraded));
        // One running version among retired ones.
        assert_eq!(state("fastino/gliner2-pii"), Some(State::Active));
        assert_eq!(
            state("google/gemma-3-12b-it"),
            None,
            "no function of that name"
        );
        // Without the functions the list still stands.
        let bare = models(LISTED, b"").unwrap();
        assert_eq!(bare.len(), v.len());
        assert!(bare.iter().all(|m| m.state.is_none()));
        for bad in ["", "{}", "{\"data\":[]}", "<html>", "[1]"] {
            assert_eq!(models(bad.as_bytes(), FUNCS), None, "{bad}");
        }
    }

    #[test]
    fn limits_are_read_and_never_assumed() {
        let body = |minute: &str, day: &str| {
            format!(
                r#"{{"rateLimits":{{"requestsPerMinute":{minute},"requestsPerDay":{day},"details":"x"}}}}"#
            )
        };
        let read = |b: String| -> Vec<(String, u64)> {
            caps(b.as_bytes(), 7)
                .unwrap()
                .into_iter()
                .map(|c| (c.label, c.max))
                .collect()
        };
        let both = read(body(r#""Up to 40 rpm""#, r#""10,000 requests per day""#));
        assert_eq!(
            both,
            [("Daily".to_string(), 10_000), ("Minute".to_string(), 40)]
        );
        assert_eq!(
            read(body(r#""Up to 15 rpm""#, "null")),
            [("Minute".to_string(), 15)]
        );
        assert!(read(body(r#""Varies by model""#, r#""0""#)).is_empty());
        assert_eq!(
            (caps(b"{}", 7), caps(b"<html>", 7), caps(b"", 7)),
            (None, None, None)
        );
    }

    #[test]
    fn answers_become_states() {
        let a = |status, retry_after| {
            refusal(Some(&Answer {
                status,
                body: vec![],
                retry_after,
            }))
        };
        assert_eq!(a(401, None), Status::KeyRefused);
        assert_eq!(a(429, Some(120)), Status::Wait(120));
        assert!(matches!(a(429, None), Status::Failed(_)));
        assert!(matches!(a(500, None), Status::Failed(_)));
        assert!(matches!(refusal(None), Status::Failed(_)));
    }

    #[test]
    fn the_account_is_recognised_but_not_kept() {
        let caller = |id: &str, products: &str| -> Caller {
            let json = format!(
                r#"{{"userId":"{id}","type":"PERSONAL_KEY","products":[{products}],"user":{{"email":"x"}}}}"#
            );
            serde_json::from_str(&json).unwrap()
        };
        let p = account(caller("someone", r#""ai-foundations""#), true);
        assert_eq!(p.plan.as_deref(), Some("Developer Program"));
        assert!(p.extra[0].1.contains("may use"));
        assert!(!format!("{p:?}").contains("someone"));
        assert_ne!(p.account, account(caller("other", ""), true).account);
        assert!(
            account(caller("x", ""), true).extra[0]
                .1
                .contains("no access")
        );
    }

    #[test]
    fn names_and_kinds() {
        assert_eq!(
            Model::from_id("google/gemma-3-12b-it").name,
            "Gemma 3 12B IT"
        );
        for (slug, k) in [
            ("nv-embedqa-mistral-7b-v2", kind::EMBEDDING),
            ("riva-translate-4b-instruct-v2", kind::TRANSLATION),
            ("starcoder2-15b", kind::CODING),
            ("gliner2-pii", kind::CLASSIFICATION),
            ("something-unknown", 0),
        ] {
            assert_eq!(kinds_from_name(slug), k, "{slug}");
        }
        let m = Model::from_id("nvidia/ai-synthetic-video-detector");
        assert_eq!((m.developer(), m.family()), ("nvidia", "synthetic"));
        assert_eq!(m.name, "Synthetic Video Detector");
        assert_eq!(m.kinds, kind::VIDEO | kind::CLASSIFICATION);
    }
}
